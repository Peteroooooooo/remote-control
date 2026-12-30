import Foundation
import RcCore
import UIKit

/// Thin Swift wrapper over the unified 14-entry / 5-callback Rust C ABI (`rc-mobile-ffi`).
/// Callbacks arrive on engine threads; video frames go straight to the video pipeline,
/// audio PCM goes to the audio handler, and everything else hops to the main actor.
final class RcBridge {
    static let shared = RcBridge()

    let video = VideoPipeline()
    typealias AudioPCMHandler = (UInt64, UInt32, UInt8, UnsafeBufferPointer<Int16>) -> Void
    private let audioLock = NSLock()
    private var audioHandler: AudioPCMHandler?
    private let tokenLock = NSLock()
    private var activeSessionToken: UInt64 = 0
    /// Set once by the app model; read from engine threads.
    weak var model: AppModel?

    private init() {
        video.requestKeyframe = { [weak self] in
            self?.requestKeyframe()
        }
    }

    func setActiveSessionToken(_ token: UInt64) {
        tokenLock.lock()
        activeSessionToken = token
        tokenLock.unlock()
    }

    func currentSessionToken() -> UInt64 {
        tokenLock.lock()
        let token = activeSessionToken
        tokenLock.unlock()
        return token
    }

    // MARK: - Control plane (3 entries: rc_init, rc_dispatch_json, rc_string_free)

    /// Returns an error text, or nil on success.
    func start(
        filesDir: String,
        deviceName: String,
        platform: String = "ios",
        lang: String? = nil,
        audioAllowed: Bool = false
    ) -> String? {
        var cb = RcCallbacksV2()
        cb.ctx = Unmanaged.passUnretained(self).toOpaque()
        cb.on_state_patch = { ctx, domainId, jsonPtr, len in
            guard let ctx, let jsonPtr, len > 0 else { return }
            let data = Data(bytes: jsonPtr, count: len)
            RcBridge.handleStatePatch(ctx: ctx, domainId: domainId, data: data)
        }
        cb.on_binary = { ctx, token, kind, metaJson, ptr, len in
            guard let ctx, let metaJson, let ptr, len > 0 else { return }
            RcBridge.handleBinary(ctx: ctx, token: token, kind: kind, metaJson: metaJson, ptr: ptr, len: len)
        }
        cb.on_cursor_pos = { ctx, token, xNorm, yNorm, visible in
            RcBridge.sessionMain(ctx, token: token) {
                $0.onCursorPos(visible: visible != 0, xNorm: CGFloat(xNorm), yNorm: CGFloat(yNorm))
            }
        }
        cb.on_video_frame = { ctx, token, meta, data, len in
            guard let ctx, let meta, let data, len > 0 else { return }
            let m = meta.pointee
            let bridge = Unmanaged<RcBridge>.fromOpaque(ctx).takeUnretainedValue()
            bridge.video.submit(
                hevc: m.codec == 1, key: m.key != 0, width: Int(m.width), height: Int(m.height),
                data: Data(bytes: data, count: len), sessionToken: token
            )
        }
        cb.on_audio_pcm = { ctx, token, rate, channels, pcmLe, len in
            guard let ctx, let pcmLe, len > 0, (1...2).contains(channels) else { return }
            let bytesPerFrame = 2 * Int(channels)
            guard len.isMultiple(of: bytesPerFrame) else { return }
            let bridge = Unmanaged<RcBridge>.fromOpaque(ctx).takeUnretainedValue()
            bridge.audioLock.lock()
            let handler = bridge.audioHandler
            bridge.audioLock.unlock()
            guard let handler else { return }
            let raw = UnsafeRawBufferPointer(start: pcmLe, count: len)
            var samples = [Int16](repeating: 0, count: len / 2)
            samples.withUnsafeMutableBytes { dst in
                dst.copyBytes(from: raw)
            }
            samples.withUnsafeBufferPointer { buf in
                handler(token, rate, channels, buf)
            }
        }

        var config: [String: Any] = [
            "platform": platform,
            "files_dir": filesDir,
            "device_name": deviceName,
            "audio_allowed": audioAllowed,
        ]
        if let lang, !lang.isEmpty {
            config["lang"] = lang
        }
        let data = try! JSONSerialization.data(withJSONObject: config)
        let status = String(decoding: data, as: UTF8.self).withCString { rc_init($0, cb) }
        switch status {
        case RC_OK: return nil
        case RC_ERR_INVALID_ARG: return "Engine initialization failed: invalid configuration"
        case RC_ERR_REJECTED: return "Engine initialization failed"
        case RC_ERR_PANIC: return "Engine initialization panicked"
        default: return "Engine initialization failed (\(status))"
        }
    }

    /// Dispatches a low-frequency JSON RPC command to the engine.
    func dispatchJson(_ reqJson: String) -> String {
        RcBridge.take(rc_dispatch_json(reqJson))
    }

    private func dispatch(_ request: [String: Any]) {
        // Internal requests contain only strings, booleans and integers.
        let data = try! JSONSerialization.data(withJSONObject: request)
        _ = dispatchJson(String(decoding: data, as: UTF8.self))
    }

    func dispatchResponse(_ request: [String: Any]) -> [String: Any]? {
        let data = try! JSONSerialization.data(withJSONObject: request)
        let raw = dispatchJson(String(decoding: data, as: UTF8.self))
        return Self.jsonObject(Data(raw.utf8))
    }

    private func dispatchOk(_ request: [String: Any]) -> Bool {
        (dispatchResponse(request)?["ok"] as? Bool) == true
    }

    // MARK: - Low-frequency RPC commands (via rc_dispatch_json)

    func setLanTargets(_ csv: String) { dispatch(["op": "set_broadcasts", "csv": csv]) }
    func setLocalSubnets(_ csv: String) { dispatch(["op": "set_local_subnets", "csv": csv]) }
    func setDeviceName(_ name: String) { dispatch(["op": "set_device_name", "name": name]) }
    func setLanguage(_ lang: String) { dispatch(["op": "set_language", "lang": lang]) }
    func sendFiles(_ json: String) -> Bool { dispatchOk(["op": "send_files", "payload": json]) }
    func sendText(_ json: String) -> Bool { dispatchOk(["op": "send_file_text", "payload": json]) }
    func cancelFileTransfer(_ json: String) -> Bool { dispatchOk(["op": "cancel_file_transfer", "payload": json]) }
    func retryFileTransfer(_ json: String) -> Bool { dispatchOk(["op": "retry_file_transfer", "payload": json]) }
    func setSelfForm(_ form: Int) { dispatch(["op": "set_self_form", "form": Self.clampU8(form)]) }
    func renameDevice(id: String, alias: String) { dispatch(["op": "rename_device", "id": id, "alias": alias]) }
    func listDevices() { dispatch(["op": "list_devices"]) }
    func triggerScan() { dispatch(["op": "trigger_scan"]) }
    func setPublicRelays(_ enabled: Bool) { dispatch(["op": "set_public_relays", "enabled": enabled]) }
    func setOwnRelayEnabled(_ url: String, enabled: Bool) {
        dispatch(["op": "set_own_relay_enabled", "url": url, "enabled": enabled])
    }
    func probeOwnRelays(watch: Bool?) {
        var request: [String: Any] = ["op": "probe_own_relays"]
        request["watch"] = watch
        dispatch(request)
    }
    func claimOwnRelay(_ code: String) -> [String: Any]? {
        dispatchResponse(["op": "claim_own_relay", "code": code])
    }
    func undoRemoveOwnRelay(_ url: String) { dispatch(["op": "undo_remove_own_relay", "url": url]) }
    func setPrimaryRelay(_ url: String) { dispatch(["op": "set_primary_relay", "url": url]) }
    func removeOwnRelay(_ url: String) { dispatch(["op": "remove_own_relay", "url": url]) }
    func networkChanged() { dispatch(["op": "network_changed"]) }
    func onForeground() { dispatch(["op": "on_foreground"]) }
    func onBackground() { dispatch(["op": "on_background"]) }

    /// Blocks a few seconds; call it off the main queue and off the input queue.
    func diagnoseNetwork(netInfoJson: String, platform: String) -> String {
        guard let resp = dispatchResponse([
            "op": "diagnose_network",
            "net_info_json": netInfoJson,
            "platform": platform,
        ]),
        let report = resp["report"],
        let data = try? JSONSerialization.data(withJSONObject: report) else {
            return ""
        }
        return String(decoding: data, as: UTF8.self)
    }

    func pasteCode(_ text: String) -> PasteResponse? {
        let data = try! JSONSerialization.data(withJSONObject: ["op": "paste_code", "text": text])
        let json = dispatchJson(String(decoding: data, as: UTF8.self))
        return try? JSONDecoder().decode(PasteResponse.self, from: Data(json.utf8))
    }

    var rooms: EasyTierRoomRPC { EasyTierRoomRPC(dispatch: dispatchResponse) }
    var pairingQR: PairingQR { PairingQR(decodeRoom: rooms.decode) }

    @discardableResult
    func setEasyTier(_ code: String) -> Bool {
        dispatchOk(["op": "set_easytier", "code": code])
    }

    /// Returns an error text, or nil on success.
    func connect(id: String, fitW: Int, fitH: Int, fps: Int, relayOnly: Bool, relayTcp: Bool,
                 screenW: Int = 1920, screenH: Int = 1080, screenHz: Int = 60,
                 watchWindows: Int = 2, sessionToken: UInt64 = 0, displayOverride: String? = nil) -> String? {
        var req: [String: Any] = [
            "op": "connect",
            "id": id,
            "fit_w": Self.clampU16(fitW),
            "fit_h": Self.clampU16(fitH),
            "fps": min(max(fps, 0), 120),
            "relay_only": relayOnly,
            "relay_tcp": relayTcp,
            "screen_w": Self.clampU16(screenW),
            "screen_h": Self.clampU16(screenH),
            "screen_hz": Self.clampU16(screenHz),
            "watch_windows": min(max(watchWindows, 0), 2),
            "token": NSNumber(value: sessionToken),
        ]
        if let displayOverride {
            req["display_override"] = displayOverride
        }
        guard let resp = dispatchResponse(req) else {
            return "Engine connection failed"
        }
        if (resp["ok"] as? Bool) == true {
            return nil
        }
        return (resp["error"] as? String) ?? "Engine connection failed"
    }

    func confirmInitialDisplay(sessionToken: UInt64) -> Bool {
        (dispatchResponse([
            "op": "confirm_initial_display",
            "token": NSNumber(value: sessionToken),
        ])?["confirmed"] as? Bool) == true
    }

    func setRelayOnly(_ on: Bool) { dispatch(["op": "set_relay_only", "relay_only": on]) }
    func setRelayTcp(_ on: Bool) { dispatch(["op": "set_relay_tcp", "relay_tcp": on]) }
    func disconnect(_ token: UInt64) { dispatch(["op": "ui_disconnect", "token": token]) }

    func ui(_ token: UInt64, _ event: [String: Any]) -> [String: Any]? {
        dispatchResponse(["op": "ui_session", "token": token, "event": event])
    }

    func effectiveStream(_ peer: String?) -> (quality: QualityPrefs, relayOnly: Bool)? {
        guard let s = dispatchResponse(["op": "get_mobile_stream", "peer": (peer as Any?) ?? NSNull()])?["stream"] as? [String: Any],
              let res = s["res"] as? Int, let fps = s["fps"] as? Int, let mbps = s["mbps"] as? Int,
              let relay = s["relay_only"] as? Bool else { return nil }
        let relayTcp = (s["relay_tcp"] as? Bool) ?? false
        return (QualityPrefs(resPreset: res, fpsPreset: fps, mbpsPreset: mbps, relayTcp: relayTcp), relay)
    }

    func saveStream(peer: String?, changes: [String: Any]) -> Bool {
        guard let prefs = dispatchResponse(["op": "get_mobile_prefs"])?["prefs"] as? [String: Any] else { return false }
        let old = peer.map { (prefs["device_streams"] as? [String: [String: Any]])?[$0] ?? [:] }
                   ?? (prefs["stream_defaults"] as? [String: Any] ?? [:])
        var overrides = old.merging(changes) { _, new in new }
        overrides.removeValue(forKey: "yuv444")
        return dispatchOk(["op": "set_mobile_stream", "peer": (peer as Any?) ?? NSNull(), "overrides": overrides])
    }
    func selectMonitor(_ index: Int) { dispatch(["op": "select_monitor", "index": Self.clampU8(index)]) }
    func setWatchWindows(_ mode: Int) { dispatch(["op": "set_watch_windows", "mode": min(max(mode, 0), 2)]) }
    func setAudioEnabled(_ enabled: Bool) { dispatch(["op": "set_audio_enabled", "enabled": enabled]) }
    func setAudioDeviceRate(_ rateHz: Int) { dispatch(["op": "set_audio_device_rate", "rate_hz": Int32(clamping: rateHz)]) }
    func setAudioVolume(_ volume: Int, commit: Bool) {
        dispatch(["op": "set_audio_volume", "volume": Int32(clamping: volume), "commit": commit])
    }
    func setHostAudioVolume(_ volume: Int, commit: Bool) {
        dispatch(["op": "set_host_audio_volume", "volume": Int32(clamping: volume), "commit": commit])
    }
    func toggleHostAudioMute() { dispatch(["op": "toggle_host_audio_mute"]) }
    func setAudioOptions(lossless: Bool, channels: Int) {
        dispatch(["op": "set_audio_options", "lossless": lossless, "channels": Int32(clamping: channels)])
    }

    /// Runs on the audio thread. Copy samples before returning if playback is asynchronous.
    func setAudioPCMHandler(_ handler: AudioPCMHandler?) {
        audioLock.lock()
        audioHandler = handler
        audioLock.unlock()
    }

    /// `hwnd` 0 goes back to the whole desktop.
    func focusWindow(_ hwnd: UInt64) { dispatch(["op": "focus_window", "hwnd": NSNumber(value: hwnd)]) }
    func moveWindowToMonitor(_ hwnd: UInt64, monitor: Int) {
        dispatch(["op": "move_window_to_monitor", "hwnd": NSNumber(value: hwnd), "monitor": Self.clampU8(monitor)])
    }
    func setMonitorDpi(monitorId: String, dpiPercent: Int) {
        dispatch(["op": "set_monitor_dpi", "id": monitorId, "dpi": Self.clampU16(dpiPercent)])
    }
    func setRememberMonitorDpi(id: String, sessionToken: UInt64, enabled: Bool) {
        dispatch(["op": "set_remember_monitor_dpi", "id": id, "token": NSNumber(value: sessionToken), "enabled": enabled])
    }

    func focusWindowForPreview(_ hwnd: UInt64, sessionToken: UInt64) {
        dispatch(["op": "focus_window_for_preview", "token": NSNumber(value: sessionToken), "hwnd": NSNumber(value: hwnd)])
    }

    func finishLivePreviewFocus(sessionToken: UInt64) {
        dispatch(["op": "finish_live_preview_focus", "token": NSNumber(value: sessionToken)])
    }

    func createVirtualDisplay(id: String, followController: Bool, width: Int, height: Int,
                              hz: Int, markHasAuto: Bool, isAutoKind: Bool) {
        dispatch([
            "op": "create_virtual_display",
            "id": id,
            "follow_controller": followController,
            "width": Self.clampU16(width),
            "height": Self.clampU16(height),
            "hz": Self.clampU16(hz),
            "mark_has_auto": markHasAuto,
            "is_auto_kind": isAutoKind,
        ])
    }

    func closeVirtualDisplay(_ id: String) { dispatch(["op": "close_virtual_display", "id": id]) }
    func setVirtualMain(_ on: Bool, width: Int, height: Int, hz: Int) {
        dispatch([
            "op": "set_virtual_main",
            "on": on,
            "width": Self.clampU16(width),
            "height": Self.clampU16(height),
            "hz": Self.clampU16(hz),
        ])
    }
    func installVirtualDisplayDriver() { dispatch(["op": "install_virtual_display_driver"]) }
    func setPrivacyScreen(_ on: Bool) { dispatch(["op": "set_privacy_screen", "on": on]) }
    func setAutoPrivacy(id: String, on: Bool) {
        guard let model else { return }
        model.io.async { [token = model.sessionGeneration] in
            self.dispatch(["op": "set_auto_privacy", "id": id, "token": NSNumber(value: token), "on": on])
        }
    }
    func setPrivacyOverlay(id: String, overlay: Bool) {
        dispatch(["op": "set_privacy_overlay", "id": id, "overlay": overlay])
    }
    func retryPrivacyWithOverlay(id: String) -> Bool {
        (dispatchResponse(["op": "retry_privacy_with_overlay", "id": id])?["retried"] as? Bool) == true
    }
    func setLockOnDisconnect(id: String, sessionToken: UInt64, on: Bool) {
        dispatch(["op": "set_lock_on_disconnect", "id": id, "token": NSNumber(value: sessionToken), "on": on])
    }
    func sendLockOnDisconnect(id: String, sessionToken: UInt64, on: Bool) {
        dispatch(["op": "send_lock_on_disconnect", "id": id, "token": NSNumber(value: sessionToken), "on": on])
    }

    func setQuality(fitW: Int, fitH: Int, shortSide: Int, fps: Int, kbps: Int, autoFps: Bool) {
        dispatch([
            "op": "set_quality",
            "fit_w": Self.clampU16(fitW),
            "fit_h": Self.clampU16(fitH),
            "short_side": Self.clampU16(shortSide),
            "fps": Self.clampU8(fps),
            "kbps": max(kbps, 0),
            "yuv444": false,
            "auto_fps": autoFps,
        ])
    }

    func installGamepadDriver(sessionToken: UInt64) {
        dispatch(["op": "install_gamepad_driver", "token": NSNumber(value: sessionToken)])
    }

    func sendUnlock(secret: String, isPin: Bool, auto: Bool) {
        guard !secret.isEmpty else { return }
        dispatch(["op": "send_unlock", "secret": secret, "is_pin": isPin, "auto": auto])
    }
    func releaseAll() { dispatch(["op": "release_all"]) }
    func openFileTransferDir() { dispatch(["op": "open_file_transfer_dir"]) }
    func clipboardApplied(sessionToken: UInt64, fingerprint: UInt64) {
        dispatch([
            "op": "clipboard_applied",
            "token": NSNumber(value: sessionToken),
            "fingerprint": NSNumber(value: fingerprint),
        ])
    }

    func remember(_ id: String) { dispatch(["op": "remember_device", "id": id]) }
    func forget(_ id: String) { dispatch(["op": "forget_device", "id": id]) }
    func agreeRemember(_ id: String) { dispatch(["op": "respond_remember", "id": id, "accept": true]) }
    func refuseRemember(_ id: String) { dispatch(["op": "respond_remember", "id": id, "accept": false]) }
    func cancelRemember(_ id: String) { dispatch(["op": "cancel_remember", "id": id]) }
    func retry(_ id: String) { dispatch(["op": "retry_device", "id": id]) }

    // MARK: - Input surface, gyro, IME, modifiers & layout RPCs

    @discardableResult
    func bindInputSurface(
        sessionToken: UInt64,
        size: CGSize,
        video: CGSize,
        pan: CGPoint,
        zoom: CGFloat,
        imeLiftY: CGFloat,
        cursor: CGPoint,
        precisionHover: Bool,
        mode: String,
        density: CGFloat,
        slop: CGFloat,
        pinchSlop: CGFloat
    ) -> Bool {
        guard sessionToken != 0, size.width > 0, size.height > 0,
              video.width > 0, video.height > 0, density > 0 else { return false }
        return dispatchOk([
            "op": "input_surface",
            "token": NSNumber(value: sessionToken),
            "config": [
                "view": [
                    "size": ["x": Double(size.width), "y": Double(size.height)],
                    "video": ["x": Double(video.width), "y": Double(video.height)],
                    "pan": ["x": Double(pan.x), "y": Double(pan.y)],
                    "zoom": Double(min(max(zoom, 1), 6)),
                    "ime_lift_y": Double(imeLiftY),
                    "cursor": ["x": Double(cursor.x), "y": Double(cursor.y)],
                    "precision_hover": precisionHover,
                ],
                "mode": mode,
                "density": Double(density),
                "slop": Double(max(slop, 0)),
                "pinch_slop": Double(max(pinchSlop, 0)),
                "profile": NSNull(),
            ],
        ])
    }

    func updateInputSurfaceView(
        sessionToken: UInt64,
        size: CGSize,
        video: CGSize,
        pan: CGPoint,
        zoom: CGFloat,
        imeLiftY: CGFloat,
        cursor: CGPoint,
        precisionHover: Bool
    ) -> Bool {
        guard sessionToken != 0, size.width > 0, size.height > 0,
              video.width > 0, video.height > 0 else { return false }
        return dispatchOk([
            "op": "input_surface_view",
            "token": NSNumber(value: sessionToken),
            "view": [
                "size": ["x": Double(size.width), "y": Double(size.height)],
                "video": ["x": Double(video.width), "y": Double(video.height)],
                "pan": ["x": Double(pan.x), "y": Double(pan.y)],
                "zoom": Double(min(max(zoom, 1), 6)),
                "ime_lift_y": Double(imeLiftY),
                "cursor": ["x": Double(cursor.x), "y": Double(cursor.y)],
                "precision_hover": precisionHover,
            ],
        ])
    }

    func surfaceCursor(sessionToken: UInt64) -> CGPoint? {
        let reply = dispatchResponse(["op": "input_surface_snapshot", "token": NSNumber(value: sessionToken)])
        guard let snapshot = reply?["snapshot"] as? [String: Any],
              let cursor = snapshot["cursor"] as? [String: Double],
              let x = cursor["x"], let y = cursor["y"] else { return nil }
        return CGPoint(x: x, y: y)
    }

    func unbindInputSurface(sessionToken: UInt64) {
        guard sessionToken != 0 else { return }
        dispatch([
            "op": "input_surface",
            "token": NSNumber(value: sessionToken),
            "config": NSNull(),
        ])
    }

    func imeTransition(sessionToken: UInt64, intent: String) -> UInt64? {
        guard sessionToken != 0,
              let resp = dispatchResponse([
                  "op": "ime_transition",
                  "token": NSNumber(value: sessionToken),
                  "intent": intent,
              ]),
              (resp["ok"] as? Bool) == true else { return nil }
        return Self.uint64(resp["generation"])
    }

    struct ModifierReply {
        let edges: [(String, Bool)]
        let states: [String: String]?
        let gesture: UInt64?
    }

    func modifierSetup(sessionToken: UInt64, lockWindowMs: UInt64, metaTapsStart: Bool) -> ModifierReply? {
        guard sessionToken != 0,
              let resp = dispatchResponse([
                  "op": "modifier_setup",
                  "token": NSNumber(value: sessionToken),
                  "lock_window_ms": NSNumber(value: lockWindowMs),
                  "meta_taps_start": metaTapsStart,
              ]),
              (resp["ok"] as? Bool) == true else { return nil }
        return Self.parseModifierReply(resp)
    }

    func modifierPress(sessionToken: UInt64, key: String) -> ModifierReply? {
        modifierAction(sessionToken: sessionToken, action: ["kind": "press", "key": key])
    }

    func modifierRelease(sessionToken: UInt64, key: String, gesture: UInt64, cancelled: Bool) -> ModifierReply? {
        modifierAction(sessionToken: sessionToken, action: [
            "kind": "release",
            "key": key,
            "gesture": NSNumber(value: gesture),
            "cancelled": cancelled,
        ])
    }

    func modifierLock(sessionToken: UInt64, key: String) -> ModifierReply? {
        modifierAction(sessionToken: sessionToken, action: ["kind": "lock", "key": key])
    }

    func modifierBeginChord(sessionToken: UInt64, consumeOneShots: Bool) -> ModifierReply? {
        modifierAction(sessionToken: sessionToken, action: [
            "kind": "begin_chord",
            "consume_one_shots": consumeOneShots,
        ])
    }

    func modifierEndChord(sessionToken: UInt64) -> ModifierReply? {
        modifierAction(sessionToken: sessionToken, action: ["kind": "end_chord"])
    }

    func modifierReleaseArmed(sessionToken: UInt64) -> ModifierReply? {
        modifierAction(sessionToken: sessionToken, action: ["kind": "release_armed"])
    }

    func modifierReleaseAll(sessionToken: UInt64) -> ModifierReply? {
        modifierAction(sessionToken: sessionToken, action: ["kind": "release_all"])
    }

    private func modifierAction(sessionToken: UInt64, action: [String: Any]) -> ModifierReply? {
        guard sessionToken != 0,
              let resp = dispatchResponse([
                  "op": "modifier_action",
                  "token": NSNumber(value: sessionToken),
                  "action": action,
              ]),
              (resp["ok"] as? Bool) == true else { return nil }
        return Self.parseModifierReply(resp)
    }

    func dockIconLayout(
        width: Int,
        height: Int,
        rgba: [UInt8],
        canvas: Int = DockIconNormalizer.outSize,
        fit: String = "optical"
    ) -> DockIconLayout? {
        let count = width * height
        guard width > 0, height > 0, canvas > 0, rgba.count == count * 4 else { return nil }
        var quads: [[Int]] = []
        quads.reserveCapacity(count)
        for i in 0..<count {
            let base = i * 4
            quads.append([Int(rgba[base]), Int(rgba[base + 1]), Int(rgba[base + 2]), Int(rgba[base + 3])])
        }
        guard let resp = dispatchResponse([
            "op": "dock_icon_layout",
            "width": width,
            "height": height,
            "pixels": quads,
            "format": "rgba",
            "fit": fit,
            "canvas": canvas,
        ]),
        (resp["ok"] as? Bool) == true,
        let cropObj = resp["crop"] as? [String: Any],
        let destArr = resp["dest"] as? [NSNumber], destArr.count == 4,
        let outPixels = resp["pixels"] as? [[NSNumber]], outPixels.count == count else {
            return nil
        }
        let crop = CGRect(
            x: Self.int(cropObj["x"]),
            y: Self.int(cropObj["y"]),
            width: Self.int(cropObj["w"]),
            height: Self.int(cropObj["h"])
        )
        let dest = CGRect(
            x: destArr[0].doubleValue,
            y: destArr[1].doubleValue,
            width: destArr[2].doubleValue,
            height: destArr[3].doubleValue
        )
        var outRgba = [UInt8](repeating: 0, count: count * 4)
        for (i, px) in outPixels.enumerated() {
            guard px.count == 4 else { return nil }
            let base = i * 4
            outRgba[base] = UInt8(clamping: px[0].intValue)
            outRgba[base + 1] = UInt8(clamping: px[1].intValue)
            outRgba[base + 2] = UInt8(clamping: px[2].intValue)
            outRgba[base + 3] = UInt8(clamping: px[3].intValue)
        }
        return DockIconLayout(crop: crop, dest: dest, rgba: outRgba)
    }

    func autoImeSetup(sessionToken: UInt64, enabled: Bool, barOpen: Bool) {
        guard sessionToken != 0 else { return }
        dispatch([
            "op": "auto_ime_setup",
            "token": NSNumber(value: sessionToken),
            "enabled": enabled,
            "bar_open": barOpen,
        ])
    }

    func autoImeDismiss(sessionToken: UInt64) {
        guard sessionToken != 0 else { return }
        dispatch([
            "op": "auto_ime_dismiss",
            "token": NSNumber(value: sessionToken),
        ])
    }

    func bottomOcclusion(keyboard: CGRect, bounds: CGRect) -> CGFloat {
        guard let resp = dispatchResponse([
            "op": "bottom_occlusion",
            "keyboard": Self.rectJson(keyboard),
            "bounds": Self.rectJson(bounds),
        ]),
        (resp["ok"] as? Bool) == true else { return 0 }
        return CGFloat(Self.double(resp["bottom"]))
    }

    func imeLift(
        focus: CGPoint,
        height: CGFloat,
        top: CGFloat,
        bottom: CGFloat,
        margin: CGFloat = 20,
        bar: CGRect? = nil
    ) -> CGFloat {
        guard height > 0 else { return 0 }
        let barVal: Any = bar.map(Self.rectJson) ?? NSNull()
        guard let resp = dispatchResponse([
            "op": "ime_lift",
            "focus": ["x": Double(focus.x), "y": Double(focus.y)],
            "height": Double(height),
            "top": Double(top),
            "bottom": Double(bottom),
            "margin": Double(margin),
            "bar": barVal,
        ]),
        (resp["ok"] as? Bool) == true else { return 0 }
        return CGFloat(Self.double(resp["lift"]))
    }

    // MARK: - Zero-JSON hot paths

    func setHevcSupported(_ supported: Bool) {
        _ = rc_report_media(0, UInt8(RC_MEDIA_HEVC_SUPPORT), supported ? 1 : 0, 0, 0)
    }

    func fallbackToH264(sessionToken: UInt64) -> Bool {
        rc_report_media(sessionToken, UInt8(RC_MEDIA_FALLBACK_H264), 0, 0, 0) == RC_OK
    }

    func requestKeyframe() {
        let token = currentSessionToken()
        guard token != 0 else { return }
        _ = rc_report_media(token, UInt8(RC_MEDIA_KEYFRAME_REQUEST), 0, 0, 0)
    }

    func audioOpen(sessionToken: UInt64, sinkId: Int64, sampleRate: Int, channels: Int) {
        guard sessionToken != 0, sinkId > 0, sampleRate > 0, (1...8).contains(channels) else { return }
        _ = rc_report_media(sessionToken, UInt8(RC_MEDIA_AUDIO_OPEN), sinkId, Int32(clamping: sampleRate), Int32(clamping: channels))
    }

    func audioConsumed(sessionToken: UInt64, sinkId: Int64, frames: Int) {
        guard sessionToken != 0, sinkId > 0, frames > 0 else { return }
        _ = rc_report_media(sessionToken, UInt8(RC_MEDIA_AUDIO_CONSUMED), sinkId, Int32(clamping: frames), 0)
    }

    func audioClose(sessionToken: UInt64, sinkId: Int64) {
        guard sessionToken != 0, sinkId > 0 else { return }
        _ = rc_report_media(sessionToken, UInt8(RC_MEDIA_AUDIO_CLOSE), sinkId, 0, 0)
    }

    /// Normalized 0…1 position on the streamed monitor.
    func mouseMove(_ nx: CGFloat, _ ny: CGFloat) {
        let token = currentSessionToken()
        guard token != 0 else { return }
        _ = rc_feed_mouse(token, UInt8(RC_MOUSE_MOVE), Self.u16(nx), Self.u16(ny), 0, 0, 0, Self.nowMs())
    }

    func mouseDelta(_ dx: Int, _ dy: Int) {
        let token = currentSessionToken()
        guard token != 0 else { return }
        _ = rc_feed_mouse(token, UInt8(RC_MOUSE_DELTA), 0, 0, 0, Int16(clamping: dx), Int16(clamping: dy), Self.nowMs())
    }

    func touchFrame(_ contacts: [(slot: UInt8, phase: UInt8, point: CGPoint)], sessionToken: UInt64) {
        let raw = contacts.map { contact in
            RcTouchContact(id: contact.slot, phase: contact.phase,
                           x: Self.u16(contact.point.x), y: Self.u16(contact.point.y))
        }
        raw.withUnsafeBufferPointer {
            _ = rc_feed_touch(sessionToken, $0.baseAddress, $0.count, Self.nowMs())
        }
    }

    func feedLocalTouch(
        sessionToken: UInt64,
        contacts: [(id: UInt8, phase: UInt8, nx: CGFloat, ny: CGFloat)],
        nowMs: Int64
    ) {
        guard sessionToken != 0 else { return }
        let raw = contacts.map { c in
            RcTouchContact(
                id: c.id,
                phase: c.phase | UInt8(RC_LOCAL_SURFACE_PHASE),
                x: Self.u16(c.nx),
                y: Self.u16(c.ny)
            )
        }
        raw.withUnsafeBufferPointer {
            _ = rc_feed_touch(sessionToken, $0.baseAddress, $0.count, nowMs)
        }
    }

    func tickFrame(sessionToken: UInt64, nowMs: Int64) -> RcFrameEffects? {
        guard sessionToken != 0 else { return nil }
        var fx = RcFrameEffects()
        guard rc_tick_frame(sessionToken, nowMs, &fx) == RC_OK else { return nil }
        return fx
    }

    func gamepad(
        buttons: UInt16,
        lt: UInt8,
        rt: UInt8,
        lx: Int16,
        ly: Int16,
        rx: Int16,
        ry: Int16,
        slot: UInt8,
        mask: UInt8,
        sessionToken: UInt64
    ) {
        _ = rc_feed_gamepad(sessionToken, slot, mask, buttons, lt, rt, lx, ly, rx, ry)
    }

    func feedGyro(sessionToken: UInt64, gx: Float, gy: Float, gz: Float, dtSec: Float, rot: UInt8) {
        guard sessionToken != 0 else { return }
        _ = rc_feed_gyro(sessionToken, gx, gy, gz, dtSec, rot)
    }

    func mouseButton(_ button: Int, down: Bool, resetIme: Bool = true) {
        if down && resetIme { model?.retireDirectIme() }
        let token = currentSessionToken()
        guard token != 0 else { return }
        let kind = UInt8(down ? RC_MOUSE_BUTTON_DOWN : RC_MOUSE_BUTTON_UP)
        let btn = UInt8(min(max(button, 0), 4))
        _ = rc_feed_mouse(token, kind, 0, 0, btn, 0, 0, Self.nowMs())
    }

    func imeProbe(sessionToken: UInt64, seq: UInt32, nx: Float, ny: Float) {
        var payload = [UInt8](repeating: 0, count: 12)
        var leSeq = seq.littleEndian
        var leX = nx.bitPattern.littleEndian
        var leY = ny.bitPattern.littleEndian
        withUnsafeBytes(of: &leSeq) { payload.replaceSubrange(0..<4, with: $0) }
        withUnsafeBytes(of: &leX) { payload.replaceSubrange(4..<8, with: $0) }
        withUnsafeBytes(of: &leY) { payload.replaceSubrange(8..<12, with: $0) }
        payload.withUnsafeBufferPointer { buf in
            _ = rc_ime_event(sessionToken, UInt8(RC_IME_PROBE), buf.baseAddress, buf.count)
        }
    }

    @discardableResult
    func imeReducerEvent(sessionToken: UInt64, kind: Int32, generation: UInt64, text: String = "") -> Bool {
        guard sessionToken != 0 else { return false }
        var payload = [UInt8](repeating: 0, count: 8)
        var leGen = generation.littleEndian
        withUnsafeBytes(of: &leGen) { payload.replaceSubrange(0..<8, with: $0) }
        if !text.isEmpty {
            payload.append(contentsOf: text.utf8)
        }
        return payload.withUnsafeBufferPointer { buf in
            rc_ime_event(sessionToken, UInt8(kind), buf.baseAddress, buf.count) == RC_OK
        }
    }

    /// phase：0 悬停、1 落笔、2 移动、3 抬笔、4 取消；悬停压力始终为零。
    func pen(phase: Int, _ nx: CGFloat, _ ny: CGFloat, pressure: CGFloat,
             tiltX: Int = 0, tiltY: Int = 0, flags: Int = 0) {
        let token = currentSessionToken()
        guard token != 0 else { return }
        let normalizedPressure = pressure.isFinite ? min(max(pressure, 0), 1) : 0
        let p = UInt16((normalizedPressure * 1024).rounded())
        _ = rc_feed_stylus(
            token,
            UInt8(min(max(phase, 0), 4)),
            Self.u16(nx),
            Self.u16(ny),
            p,
            Int8(min(max(tiltX, -90), 90)),
            Int8(min(max(tiltY, -90), 90)),
            UInt8(min(max(flags, 0), 255)),
            Self.nowMs()
        )
    }

    func wheel(_ delta: Int, horizontal: Bool) {
        let token = currentSessionToken()
        guard token != 0 else { return }
        let d = Int16(clamping: delta)
        if horizontal {
            _ = rc_feed_mouse(token, UInt8(RC_MOUSE_WHEEL_H), 0, 0, 0, d, 0, Self.nowMs())
        } else {
            _ = rc_feed_mouse(token, UInt8(RC_MOUSE_WHEEL_V), 0, 0, 0, 0, d, Self.nowMs())
        }
    }

    func key(_ scan: Int, down: Bool) {
        let token = currentSessionToken()
        guard token != 0 else { return }
        _ = rc_feed_key(token, UInt16(min(max(scan, 0), 0xFFFF)), down ? 1 : 0)
    }

    func text(_ s: String) {
        guard !s.isEmpty else { return }
        let token = currentSessionToken()
        guard token != 0 else { return }
        let bytes = Array(s.utf8)
        bytes.withUnsafeBufferPointer { buf in
            _ = rc_feed_text(token, buf.baseAddress, buf.count)
        }
    }

    /// Sends a local clipboard payload (`format`: 1 = UTF-8 text, 2 = PNG image).
    func sendClipboard(sessionToken: UInt64, format: UInt8, data: Data, manual: Bool) {
        guard !data.isEmpty, sessionToken != 0 else { return }
        data.withUnsafeBytes { raw in
            guard let base = raw.baseAddress?.assumingMemoryBound(to: UInt8.self) else { return }
            _ = rc_send_clipboard(sessionToken, format, base, raw.count, manual ? 1 : 0)
        }
    }

    // MARK: - Callback demux

    private static func handleStatePatch(ctx: UnsafeMutableRawPointer, domainId: UInt32, data: Data) {
        if Int32(domainId) == RC_DOMAIN_DEVICES {
            let s = String(decoding: data, as: UTF8.self)
            main(ctx) { $0.onDevicesUpdated(s) }
            return
        }
        guard let obj = jsonObject(data) else { return }
        let token = uint64(obj["token"])
        switch Int32(domainId) {
        case RC_DOMAIN_SESSION:
            switch obj["op"] as? String {
            case "route_changed":
                let relayOnly = (obj["relay_only"] as? Bool) ?? false
                sessionMain(ctx, token: token) { $0.onRouteChanged(relayOnly) }
            case "host_mac":
                let mac = (obj["mac"] as? Bool) ?? false
                sessionMain(ctx, token: token) { $0.onHostMac(mac) }
            case "host_linux":
                let linux = (obj["linux"] as? Bool) ?? false
                sessionMain(ctx, token: token) { $0.onHostLinux(linux) }
            default:
                guard let state = obj["state"] as? String else { return }
                let message = (obj["message"] as? String) ?? ""
                sessionMain(ctx, token: token) { m in m.onSessionState(state, message); m.refreshPresentation() }
            }
        case RC_DOMAIN_STREAM_INFO:
            let w = int(obj["width"]), h = int(obj["height"])
            let softwareEncoder = (obj["software_encoder"] as? Bool) ?? false
            sessionMain(ctx, token: token) {
                $0.onStreamInfo(width: w, height: h, softwareEncoder: softwareEncoder)
            }
        case RC_DOMAIN_MONITORS:
            guard let json = obj["monitors_json"] as? String else { return }
            let session = (obj["view"] as? [String: Any])?["session"] as? [String: Any]
            let current = (session?["display"] as? [String: Any])?["index"] as? Int
            sessionMain(ctx, token: token) { $0.onMonitors(json, current: current) }
        case RC_DOMAIN_WINDOWS:
            guard let json = obj["windows_json"] as? String else { return }
            sessionMain(ctx, token: token) { $0.onWindows(json); $0.refreshPresentation() }
        case RC_DOMAIN_STATS:
            let fps = int(obj["fps"]), kbps = int(obj["kbps"]), rtt = int(obj["rtt_ms"])
            let pathKind = (obj["path_kind"] as? String) ?? ""
            sessionMain(ctx, token: token) { $0.onStats(fps: fps, kbps: kbps, rttMs: rtt, pathKind: pathKind) }
        case RC_DOMAIN_HINT:
            let code = int(obj["code"])
            let message = (obj["message"] as? String) ?? ""
            sessionMain(ctx, token: token) { $0.onHint(code: code, message: message) }
        case RC_DOMAIN_NOTICE:
            let message = (obj["message"] as? String) ?? ""
            if token == 0 {
                main(ctx) { $0.showToast(message) }
            } else {
                sessionMain(ctx, token: token) { $0.showToast(message) }
            }
        case RC_DOMAIN_CURSOR:
            guard let op = obj["op"] as? String else { return }
            switch op {
            case "use":
                let id = int(obj["id"])
                sessionMain(ctx, token: token) { $0.onCursorUse(id) }
            case "hidden":
                sessionMain(ctx, token: token) { $0.onCursorHidden() }
            case "meta":
                let kind = int(obj["kind"])
                sessionMain(ctx, token: token) { m in if m.cursorMetaKind != kind { m.cursorMetaKind = kind } }
            default:
                break
            }
        case RC_DOMAIN_AUDIO:
            guard let json = obj["audio_json"] as? String else { return }
            sessionMain(ctx, token: token) { $0.onAudioState(json) }
        case RC_DOMAIN_VDISPLAY:
            guard let op = obj["op"] as? String else { return }
            switch op {
            case "driver_status":
                let status = int(obj["status"])
                let error = (obj["error"] as? String) ?? ""
                sessionMain(ctx, token: token) { $0.onVdriverStatus(status, error: error) }
            case "error":
                let message = (obj["message"] as? String) ?? ""
                sessionMain(ctx, token: token) { $0.onVdisplayError(message) }
            case "pref":
                let prefJson = (obj["pref_json"] as? String) ?? ""
                sessionMain(ctx, token: token) { $0.onVdisplayPref(prefJson) }
            default:
                break
            }
        case RC_DOMAIN_SECURITY:
            guard let op = obj["op"] as? String else { return }
            switch op {
            case "privacy":
                let on = obj["on"] as? Bool ?? false
                let error = obj["error"] as? String ?? ""
                let allowed = obj["allowed"] as? Bool ?? false
                let physical = obj["physical"] as? Bool ?? false
                sessionMain(ctx, token: token) {
                    $0.onPrivacyScreenState(on: on, error: error, allowed: allowed, physical: physical)
                    $0.refreshPresentation()
                }
            case "lock_state":
                guard let locked = obj["locked"] as? Bool else { return }
                let canUnlock = (obj["can_unlock"] as? Bool) ?? false
                sessionMain(ctx, token: token) { $0.onLockState(locked: locked, canUnlock: canUnlock) }
            case "unlock_result":
                let ok = (obj["ok"] as? Bool) ?? false
                let reason = UInt8(clamping: int(obj["reason"]))
                sessionMain(ctx, token: token) { $0.onUnlockResult(ok: ok, reason: reason) }
            default:
                break
            }
        case RC_DOMAIN_FILES:
            switch obj["op"] as? String {
            case "pending":
                guard let payload = obj["data"] as? String else { return }
                main(ctx) { FileTransfers.shared.receivePending(payload, model: $0) }
            case "transfers":
                guard let payload = obj["data"] as? String else { return }
                main(ctx) { FileTransfers.shared.update(payload, model: $0) }
            case "file_view":
                main(ctx) { _ in FileTransfers.shared.refreshRows() }
            default: break
            }
        case 15: // Frozen low-frequency projection; neither header changes.
            switch obj["op"] as? String {
            case "ui":
                main(ctx) { $0.refreshPresentation() }
            case "mobile_prefs":
                if obj["migrated"] as? Bool == true { main(ctx) { $0.refreshPrefs() } }
            default: break
            }
        case RC_DOMAIN_INPUT:
            guard let op = obj["op"] as? String else { return }
            switch op {
            case "relative_mouse":
                let active = (obj["active"] as? Bool) ?? false
                sessionMain(ctx, token: token) { $0.onRelativeMouse(active) }
            case "touch_capability":
                let supported = (obj["supported"] as? Bool) ?? false
                sessionMain(ctx, token: token) { $0.onTouchCapability(supported) }
            case "ime_target":
                let seq = UInt32(truncatingIfNeeded: uint64(obj["seq"]))
                let field = UInt32(truncatingIfNeeded: uint64(obj["field"]))
                var directive: AutoImeDirective? = nil
                if let auto = obj["auto_ime"] as? [String: Any], let open = auto["open"] as? Bool {
                    if open {
                        directive = .open(
                            field: UInt32(truncatingIfNeeded: uint64(auto["field"])),
                            x: CGFloat(double(auto["x"])),
                            y: CGFloat(double(auto["y"])),
                            openedBar: (auto["opened_bar"] as? Bool) ?? false
                        )
                    } else {
                        directive = .close(closeBar: (auto["close_bar"] as? Bool) ?? false)
                    }
                }
                sessionMain(ctx, token: token) { $0.onImeTarget(seq: seq, field: field, autoIme: directive) }
            case "confirmed_tap":
                let x = CGFloat(double(obj["x"]))
                let y = CGFloat(double(obj["y"]))
                sessionMain(ctx, token: token) { $0.onConfirmedTap(nx: x, ny: y) }
            case "toggle_keyboard":
                sessionMain(ctx, token: token) { $0.onToggleKeyboard() }
            case "ime_chord_text":
                let generation = uint64(obj["generation"])
                let text = (obj["text"] as? String) ?? ""
                sessionMain(ctx, token: token) { $0.onImeChordText(generation: generation, text: text) }
            case "gamepad_rumble":
                let slot = int(obj["slot"])
                let large = UInt8(clamping: int(obj["large_motor"]))
                let small = UInt8(clamping: int(obj["small_motor"]))
                sessionMain(ctx, token: token) { $0.onGamepadRumble(token, slot, large, small) }
            case "gamepad_driver":
                let status = int(obj["status"])
                let error = (obj["error"] as? String) ?? ""
                sessionMain(ctx, token: token) { $0.onGamepadDriverStatus(status, error: error) }
            default:
                break
            }
        default:
            break
        }
    }

    private static func handleBinary(
        ctx: UnsafeMutableRawPointer,
        token: UInt64,
        kind: UInt32,
        metaJson: UnsafePointer<CChar>,
        ptr: UnsafePointer<UInt8>,
        len: Int
    ) {
        let metaStr = String(cString: metaJson)
        guard let meta = jsonObject(Data(metaStr.utf8)) else { return }
        switch Int32(kind) {
        case RC_BIN_APP_ICON:
            // Decode and normalize off the main queue; icons and thumbnails arrive in bursts.
            // UIImage(data:) only parses the header, so force the pixel decode here.
            guard let appKey = meta["app_key"] as? String,
                  let image = decodedImage(Data(bytes: ptr, count: len)) else { return }
            let dock = normalizedDockImage(from: image)
            sessionMain(ctx, token: token) { $0.onAppIcon(appKey, image: image, dockImage: dock) }
        case RC_BIN_WINDOW_THUMB:
            let hwnd = uint64(meta["hwnd"])
            guard let image = decodedImage(Data(bytes: ptr, count: len)) else { return }
            sessionMain(ctx, token: token) { $0.onWindowThumb(hwnd, image: image) }
        case RC_BIN_CURSOR_SHAPE:
            let id = int(meta["id"])
            guard let glyph = CursorGlyph.make(
                width: int(meta["width"]),
                height: int(meta["height"]),
                displayWidth: int(meta["disp_w"]),
                displayHeight: int(meta["disp_h"]),
                hotX: int(meta["hot_x"]),
                hotY: int(meta["hot_y"]),
                rgba: ptr,
                len: len
            ) else { return }
            sessionMain(ctx, token: token) { $0.onCursorShape(id: id, glyph: glyph) }
        case RC_BIN_CLIPBOARD:
            let format = UInt8(clamping: int(meta["format"]))
            let fingerprint = uint64(meta["fingerprint"])
            let payload = Data(bytes: ptr, count: len)
            sessionMain(ctx, token: token) { $0.onRemoteClipboard(format: format, data: payload, fingerprint: fingerprint) }
        default:
            break
        }
    }

    // MARK: - Helpers

    private static func nowMs() -> Int64 {
        Int64(ProcessInfo.processInfo.systemUptime * 1000)
    }

    private static func clampU8(_ v: Int) -> Int {
        min(max(v, 0), Int(UInt8.max))
    }

    private static func clampU16(_ v: Int) -> Int {
        min(max(v, 0), Int(UInt16.max))
    }

    private static func u16(_ v: CGFloat) -> UInt16 {
        guard v.isFinite else { return 0 }
        return UInt16((min(max(v, 0), 1) * 65535).rounded())
    }

    private static func jsonObject(_ data: Data) -> [String: Any]? {
        (try? JSONSerialization.jsonObject(with: data)) as? [String: Any]
    }

    private static func int(_ value: Any?) -> Int {
        (value as? NSNumber)?.intValue ?? 0
    }

    private static func uint64(_ value: Any?) -> UInt64 {
        (value as? NSNumber)?.uint64Value ?? 0
    }

    private static func double(_ value: Any?) -> Double {
        (value as? NSNumber)?.doubleValue ?? 0
    }

    private static func rectJson(_ r: CGRect) -> [String: Any] {
        [
            "left": Double(r.minX),
            "top": Double(r.minY),
            "right": Double(r.maxX),
            "bottom": Double(r.maxY),
        ]
    }

    private static func parseModifierReply(_ resp: [String: Any]) -> ModifierReply {
        let edges = parseModifierEdges(resp["edges"])
        let states = resp["states"] as? [String: String]
        let gesture = resp["gesture"].map(uint64)
        return ModifierReply(edges: edges, states: states, gesture: gesture)
    }

    private static func parseModifierEdges(_ value: Any?) -> [(String, Bool)] {
        guard let list = value as? [[Any]] else { return [] }
        return list.compactMap { pair in
            guard pair.count == 2, let key = pair[0] as? String, let down = pair[1] as? Bool else { return nil }
            return (key, down)
        }
    }

    /// Copies and frees a string returned by the engine.
    private static func take(_ p: UnsafeMutablePointer<CChar>?) -> String {
        guard let p else { return "" }
        defer { rc_string_free(p) }
        return String(cString: p)
    }

    /// Runs `body` on the main queue, where the app model lives.
    fileprivate static func main(_ ctx: UnsafeMutableRawPointer?, _ body: @escaping (AppModel) -> Void) {
        guard let ctx else { return }
        let bridge = Unmanaged<RcBridge>.fromOpaque(ctx).takeUnretainedValue()
        DispatchQueue.main.async {
            if let m = bridge.model { body(m) }
        }
    }

    /// Runs `body` on the main queue only while `token` is still the current active session.
    fileprivate static func sessionMain(_ ctx: UnsafeMutableRawPointer?, token: UInt64, _ body: @escaping (AppModel) -> Void) {
        guard let ctx, token != 0 else { return }
        let bridge = Unmanaged<RcBridge>.fromOpaque(ctx).takeUnretainedValue()
        DispatchQueue.main.async {
            guard let m = bridge.model, m.matchesSessionToken(token) else { return }
            body(m)
        }
    }

    /// A PNG decoded to pixels now, on the calling thread (falls back to the lazy image).
    static func decodedImage(_ data: Data) -> UIImage? {
        guard let image = UIImage(data: data) else { return nil }
        return image.preparingForDisplay() ?? image
    }

    /// Normalizes a decoded Windows app icon into a 128×128 macOS-style dock tile on the calling thread.
    static func normalizedDockImage(from image: UIImage) -> UIImage {
        guard let cg = image.cgImage,
              let normCG = DockIconNormalizer.normalize(cg, layout: { w, h, rgba, canvas in
                  RcBridge.shared.dockIconLayout(width: w, height: h, rgba: rgba, canvas: canvas)
              }) else {
            return image
        }
        let wrapped = UIImage(cgImage: normCG, scale: 2.0, orientation: .up)
        return wrapped.preparingForDisplay() ?? wrapped
    }
}
