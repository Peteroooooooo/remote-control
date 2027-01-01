//! Unified 14-entry / 5-callback C ABI shell over `rc-mobile` for Android, iOS, and HarmonyOS.
//!
//! Matching header: `crates/rc-mobile-ffi/include/rc_mobile.h`.
//! Zero UniFFI; all entry points are unwind-guarded via `rc_mobile::ffi_common::ffi_guard`.

#[cfg(test)]
mod contract_tests;
mod editor;
mod media;
mod surface;
mod vkbm;
mod ui_state;
mod input {
    include!("input.rs");

    impl Input {
        pub(super) fn promote_pointer_modifiers(&mut self, mut key: impl FnMut(u16, bool)) {
            let Some(latch) = &mut self.modifiers else { return };
            // A pointer consumes no one-shots. A promoted finger owns its up edge
            // until finger release, not until the accompanying click/wheel ends.
            for edge in latch.begin_chord(false) {
                let scan = match edge.0 {
                    Modifier::Ctrl => 0x1d,
                    Modifier::Alt => 0x38,
                    Modifier::Shift => 0x2a,
                    Modifier::Meta => 0xe05b,
                    Modifier::RightCtrl => 0xe01d,
                    Modifier::RightAlt => 0xe038,
                    Modifier::RightShift => 0x36,
                    Modifier::RightMeta => 0xe05c,
                };
                key(scan, edge.1);
            }
        }
    }
}

use std::{
    ffi::{CStr, c_char, c_void},
    net::{IpAddr, Ipv4Addr},
    path::PathBuf,
    slice,
    sync::{Arc, Mutex, RwLock},
};

use rc_mobile::{
    clipboard_policy::ClipboardLimits,
    engine::Engine,
    ffi_common::{cs, ffi_guard as ffi, free_c_string, out},
    i18n, net_util,
    qr_pairing::{self, QrPayload},
    rpc,
};
use rc_proto::proto::{GamepadState, MAX_TOUCH_CONTACTS, TouchContact, TouchFrame};
use rc_viewer::session::Callback;
use serde::Deserialize;
use serde_json::json;

pub const RC_GAMEPAD_MASK_UNAVAILABLE: u8 = u8::MAX;
pub const RC_OK: i32 = 0;
pub const RC_ERR_INVALID_ARG: i32 = -1;
pub const RC_ERR_NOT_INIT: i32 = -2;
pub const RC_ERR_STALE_TOKEN: i32 = -3;
pub const RC_ERR_REJECTED: i32 = -4;
pub const RC_ERR_PANIC: i32 = -5;

pub const RC_DOMAIN_DEVICES: u32 = 1;
pub const RC_DOMAIN_SESSION: u32 = 2;
pub const RC_DOMAIN_STREAM_INFO: u32 = 3;
pub const RC_DOMAIN_MONITORS: u32 = 4;
pub const RC_DOMAIN_WINDOWS: u32 = 5;
pub const RC_DOMAIN_STATS: u32 = 6;
pub const RC_DOMAIN_HINT: u32 = 7;
pub const RC_DOMAIN_NOTICE: u32 = 8;
pub const RC_DOMAIN_CURSOR: u32 = 9;
pub const RC_DOMAIN_AUDIO: u32 = 10;
pub const RC_DOMAIN_VDISPLAY: u32 = 11;
pub const RC_DOMAIN_SECURITY: u32 = 12;
pub const RC_DOMAIN_FILES: u32 = 13;
pub const RC_DOMAIN_INPUT: u32 = 14;
// JSON-only projections. Older clients ignore this domain; no C declarations change.
const RC_DOMAIN_UI: u32 = 15;

pub const RC_BIN_APP_ICON: u32 = 1;
pub const RC_BIN_WINDOW_THUMB: u32 = 2;
pub const RC_BIN_CURSOR_SHAPE: u32 = 3;
pub const RC_BIN_CLIPBOARD: u32 = 4;

pub const RC_MOUSE_MOVE: u8 = 0;
pub const RC_MOUSE_BUTTON_DOWN: u8 = 1;
pub const RC_MOUSE_BUTTON_UP: u8 = 2;
pub const RC_MOUSE_WHEEL_V: u8 = 3;
pub const RC_MOUSE_WHEEL_H: u8 = 4;
pub const RC_MOUSE_DELTA: u8 = 5;

pub const RC_IME_TAP_UP: u8 = 0;
pub const RC_IME_PROBE: u8 = 1;
pub const RC_IME_COMMIT_TEXT: u8 = 2;
pub const RC_IME_PREEDIT: u8 = 3;
pub const RC_IME_CANCEL_COMPOSITION: u8 = 4;
pub const RC_IME_FINALIZE: u8 = 5;
pub const RC_IME_BACKSPACE: u8 = 6;
pub const RC_IME_ENTER: u8 = 7;
pub const RC_IME_SEND_DRAFT: u8 = 8;
pub const RC_IME_SEND_DRAFT_ENTER: u8 = 9;

pub const RC_MEDIA_KEYFRAME_REQUEST: u8 = 0;
pub const RC_MEDIA_FALLBACK_H264: u8 = 1;
pub const RC_MEDIA_HEVC_SUPPORT: u8 = 2;
pub const RC_MEDIA_VIDEO_OPEN: u8 = 3;
pub const RC_MEDIA_VIDEO_PRESENTED: u8 = 4;
pub const RC_MEDIA_VIDEO_DISCARDED: u8 = 5;
pub const RC_MEDIA_VIDEO_CLOSE: u8 = 6;
pub const RC_MEDIA_VIDEO_POLL: u8 = 7;
pub const RC_MEDIA_AUDIO_OPEN: u8 = 8;
pub const RC_MEDIA_AUDIO_CONSUMED: u8 = 9;
pub const RC_MEDIA_AUDIO_CLOSE: u8 = 10;
pub const RC_MEDIA_AUDIO_DISCARDED: u8 = 11;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct RcTouchContact {
    pub id: u8,
    pub phase: u8,
    pub x: u16,
    pub y: u16,
}

const _: () = assert!(size_of::<RcTouchContact>() == 6);

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct RcVideoFrameMeta {
    pub codec: i32,
    pub key: u8,
    pub _pad: [u8; 3],
    pub width: i32,
    pub height: i32,
    pub host_us: i64,
    pub epoch: u32,
    pub frame: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RcFrameEffects {
    pub viewport_scale: f32,
    pub viewport_pan_x: f32,
    pub viewport_pan_y: f32,
    pub haptics_cue: u8,
    pub wants_vsync: u8,
    pub _pad: [u8; 2],
    pub next_deadline_ms: i64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct RcCallbacksV2 {
    pub ctx: *mut c_void,
    pub on_state_patch:
        Option<extern "C" fn(ctx: *mut c_void, domain_id: u32, json_ptr: *const c_char, len: usize)>,
    pub on_binary: Option<
        extern "C" fn(
            ctx: *mut c_void,
            token: u64,
            kind: u32,
            meta_json: *const c_char,
            ptr: *const u8,
            len: usize,
        ),
    >,
    pub on_cursor_pos:
        Option<extern "C" fn(ctx: *mut c_void, token: u64, x_norm: f32, y_norm: f32, visible: u8)>,
    pub on_video_frame: Option<
        extern "C" fn(
            ctx: *mut c_void,
            token: u64,
            meta: *const RcVideoFrameMeta,
            data: *const u8,
            len: usize,
        ),
    >,
    pub on_audio_pcm: Option<
        extern "C" fn(
            ctx: *mut c_void,
            token: u64,
            rate: u32,
            channels: u8,
            pcm_le: *const u8,
            len: usize,
        ),
    >,
}

const _: () = assert!(size_of::<RcCallbacksV2>() == 6 * size_of::<usize>());

// SAFETY: The host promises `ctx` is thread-safe and outlives in-flight callbacks.
unsafe impl Send for RcCallbacksV2 {}
unsafe impl Sync for RcCallbacksV2 {}

impl Default for RcCallbacksV2 {
    fn default() -> Self {
        Self {
            ctx: std::ptr::null_mut(),
            on_state_patch: None,
            on_binary: None,
            on_cursor_pos: None,
            on_video_frame: None,
            on_audio_pcm: None,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum PlatformKind {
    Android,
    Ios,
    #[serde(rename = "ipados")]
    IpadOs,
    #[serde(rename = "harmonyos")]
    HarmonyOs,
}

impl PlatformKind {
    fn clipboard_limits(&self) -> ClipboardLimits {
        match self {
            PlatformKind::Ios | PlatformKind::IpadOs => ClipboardLimits::IOS,
            PlatformKind::Android | PlatformKind::HarmonyOs => ClipboardLimits::ANDROID_HARMONY,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InitConfig {
    platform: PlatformKind,
    files_dir: String,
    device_name: String,
    #[serde(default)]
    lang: Option<String>,
    #[serde(default = "default_true")]
    audio_allowed: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum PreInitCommand {
    DockIconLayout {
        width: u16,
        height: u16,
        pixels: Vec<[u8; 4]>,
        #[serde(default)]
        format: media::PixelFormat,
        fit: rc_mobile::media::dock_icon::Fit,
        canvas: Option<u16>,
    },
    ParseQr { raw: String },
    ParseHostPort { input: String },
    NormalizeAlias { alias: String },
    SetDnsServers { csv: String },
    SetBroadcasts { csv: String },
    SetLocalSubnets { csv: String },
    Disconnect {},
    UiDisconnect { token: u64 },
    Shutdown {},
    OnBackground {},
    OnForeground {},
    #[serde(untagged)]
    Room(rpc::RoomCommand),
}

#[derive(Default)]
struct SessionCore {
    token: u64,
    generation: u64,
    connected: bool,
    outputs: media::Outputs,
    input: input::Input,
    surface: Option<surface::Surface>,
}

impl SessionCore {
    fn input_available(&self, foreground: bool) -> bool {
        foreground && self.connected
    }
}

struct FfiCallback {
    cb: RwLock<RcCallbacksV2>,
    core: Mutex<SessionCore>,
    ui: Mutex<ui_state::Ui>,
    editors: Mutex<editor::Drafts>,
}

impl FfiCallback {
    fn new(callbacks: RcCallbacksV2) -> Self {
        Self {
            cb: RwLock::new(callbacks),
            core: Mutex::default(),
            ui: Mutex::default(),
            editors: Mutex::default(),
        }
    }

    fn owns_ui_token(&self, token: u64) -> bool {
        with_runtime(|rt| std::ptr::eq(self,rt.callback.as_ref()) &&
            rt.engine.app_state().session().is_some_and(|s| s.token.get() == token)).unwrap_or(false)
    }

    fn current(&self) -> RcCallbacksV2 {
        *self.cb.read().unwrap_or_else(|e| e.into_inner())
    }

    fn session<R>(&self, eng: &Engine, token: u64, f: impl FnOnce(&mut SessionCore) -> R) -> Option<R> {
        self.session_guard(eng, token).map(|mut core| f(&mut core))
    }

    fn session_guard(&self, eng: &Engine, token: u64) -> Option<std::sync::MutexGuard<'_, SessionCore>> {
        let mut core = self.core.lock().unwrap();
        let generation = eng.session_generation(token)?;
        if (core.token, core.generation) != (token, generation) {
            *core = SessionCore { token, generation, ..Default::default() };
        }
        Some(core)
    }

    fn replace(&self, callbacks: RcCallbacksV2, engine: &Engine) {
        let mut core = self.core.lock().unwrap();
        core.stop_surface(engine);
        if core.input.modifiers_down() { engine.release_session_input(core.token); }
        core.input.suspend();
        core.outputs = media::Outputs::default();
        drop(core);
        *self.ui.lock().unwrap() = Default::default();
        *self.cb.write().unwrap_or_else(|e| e.into_inner()) = callbacks;
    }

    fn emit_patch(&self, domain_id: u32, payload: &str) {
        let cb = self.current();
        if let Some(f) = cb.on_state_patch {
            let c = cs(payload);
            f(cb.ctx, domain_id, c.as_ptr(), c.as_bytes().len());
        }
    }
    fn emit_binary(&self, token: u64, kind: u32, meta_json: &str, data: &[u8]) {
        let cb = self.current();
        if let Some(f) = cb.on_binary {
            let meta = cs(meta_json);
            f(cb.ctx, token, kind, meta.as_ptr(), data.as_ptr(), data.len());
        }
    }
}

impl Callback for FfiCallback {
    fn on_devices_updated(&self, devices_json: &str) {
        self.emit_patch(RC_DOMAIN_DEVICES, devices_json);
    }

    fn on_session_state(&self, token: u64, state: &str, message: &str) {
        if matches!(state, "disconnected" | "error") {
            // The wire session can end without `Engine::disconnect_current`.
            // Release locally owned controls before retiring the session core,
            // otherwise a held modifier or surface drag can remain active on
            // the host until another input event arrives.
            with_runtime(|rt| {
                if std::ptr::eq(self, rt.callback.as_ref()) {
                    self.session(&rt.engine, token, |c| {
                        c.stop_surface(&rt.engine);
                        if c.input.modifiers_down() {
                            rt.engine.release_session_input(token);
                        }
                        c.input.suspend();
                    });
                }
            });
            let mut core = self.core.lock().unwrap();
            if core.token == token { *core = SessionCore::default(); }
        } else {
            with_runtime(|rt| {
                if std::ptr::eq(self, rt.callback.as_ref()) {
                    self.session(&rt.engine, token, |c| {
                        c.connected = state == "connected";
                        if !c.connected {
                            c.stop_surface(&rt.engine);
                            if c.input.modifiers_down() { rt.engine.release_session_input(token); }
                            c.input.suspend();
                        }
                    });
                }
            });
        }
        let Some(view) = self.phase(token, state) else { return };
        self.emit_patch(
            RC_DOMAIN_SESSION,
            &json!({"token": token, "state": state, "message": message, "view":view}).to_string(),
        );
    }

    fn on_stream_info(&self, token: u64, w: i32, h: i32, enc: &str, fps: i32, max_kbps: i32, software_encoder: bool) {
        self.emit_patch(
            RC_DOMAIN_STREAM_INFO,
            &json!({"token": token, "width": w, "height": h, "encoder": enc, "fps": fps, "max_kbps": max_kbps,
                    "software_encoder": software_encoder}).to_string(),
        );
    }

    fn on_monitors(&self, token: u64, monitors_json: &str, current_index: i32) {
        let Some(view) = self.monitors(token, monitors_json, current_index) else { return };
        self.emit_patch(
            RC_DOMAIN_MONITORS,
            &json!({"token": token, "monitors_json": monitors_json, "current_index": current_index,"view":view}).to_string(),
        );
    }

    fn on_windows(&self, token: u64, windows_json: &str) {
        let Some(view) = self.windows(token, windows_json) else { return };
        self.emit_patch(
            RC_DOMAIN_WINDOWS,
            &json!({"token": token, "windows_json": windows_json,"view":view}).to_string(),
        );
    }

    fn on_app_icon(&self, token: u64, app_key: &str, png: &[u8]) {
        if rc_mobile::media::dock_icon::decode_size(png).is_some() {
            self.emit_binary(token, RC_BIN_APP_ICON, &json!({"app_key": app_key}).to_string(), png);
        }
    }

    fn on_window_thumb(&self, token: u64, hwnd: u64, png: &[u8]) {
        self.emit_binary(token, RC_BIN_WINDOW_THUMB, &json!({"hwnd": hwnd}).to_string(), png);
    }

    fn on_stats(&self, token: u64, fps: i32, kbps: i32, rtt_ms: i32, path_kind: &str) {
        self.emit_patch(
            RC_DOMAIN_STATS,
            &json!({"token": token, "fps": fps, "kbps": kbps, "rtt_ms": rtt_ms, "path_kind": path_kind}).to_string(),
        );
    }

    fn on_hint(&self, token: u64, code: i32, message: &str) {
        self.emit_patch(
            RC_DOMAIN_HINT,
            &json!({"token": token, "code": code, "message": message}).to_string(),
        );
    }

    fn on_notice(&self, token: u64, message: &str) {
        self.emit_patch(
            RC_DOMAIN_NOTICE,
            &json!({"token": token, "message": message}).to_string(),
        );
    }

    fn on_cursor_shape(
        &self,
        token: u64,
        id: i32,
        width: i32,
        height: i32,
        disp_w: i32,
        disp_h: i32,
        hot_x: i32,
        hot_y: i32,
        rgba: &[u8],
    ) {
        let meta = json!({
            "id": id, "width": width, "height": height,
            "disp_w": disp_w, "disp_h": disp_h, "hot_x": hot_x, "hot_y": hot_y
        });
        self.emit_binary(token, RC_BIN_CURSOR_SHAPE, &meta.to_string(), rgba);
    }

    fn on_cursor_use(&self, token: u64, id: i32) {
        self.emit_patch(RC_DOMAIN_CURSOR, &json!({"token": token, "op": "use", "id": id}).to_string());
    }

    fn on_cursor_hidden(&self, token: u64) {
        self.emit_patch(RC_DOMAIN_CURSOR, &json!({"token": token, "op": "hidden"}).to_string());
    }

    fn on_cursor_meta(&self, token: u64, kind: i32) {
        self.emit_patch(RC_DOMAIN_CURSOR, &json!({"token": token, "op": "meta", "kind": kind}).to_string());
    }

    fn on_cursor_pos(&self, token: u64, visible: bool, x: i32, y: i32) {
        let x_norm = (x.clamp(0, 65535) as f32) / 65535.0;
        let y_norm = (y.clamp(0, 65535) as f32) / 65535.0;
        let mut core = self.core.lock().unwrap();
        if core.token == token && let Some(s) = &mut core.surface { s.cursor(x_norm, y_norm); }
        drop(core);
        let cb = self.current();
        if let Some(f) = cb.on_cursor_pos {
            f(cb.ctx, token, x_norm, y_norm, u8::from(visible));
        }
    }

    fn on_vdriver_status(&self, token: u64, status: i32, error: &str) {
        self.emit_patch(
            RC_DOMAIN_VDISPLAY,
            &json!({"token": token, "op": "driver_status", "status": status, "error": error}).to_string(),
        );
    }

    fn on_vdisplay_error(&self, token: u64, message: &str) {
        self.emit_patch(
            RC_DOMAIN_VDISPLAY,
            &json!({"token": token, "op": "error", "message": message}).to_string(),
        );
    }

    fn on_vdisplay_pref(&self, token: u64, pref_json: &str) {
        if !self.owns_ui_token(token) { return; }
        self.emit_patch(
            RC_DOMAIN_VDISPLAY,
            &json!({"token": token, "op": "pref", "pref_json": pref_json}).to_string(),
        );
    }

    fn on_audio_state(&self, token: u64, audio_json: &str) {
        if !self.owns_ui_token(token) { return; }
        self.emit_patch(
            RC_DOMAIN_AUDIO,
            &json!({"token": token, "audio_json": audio_json}).to_string(),
        );
    }

    fn on_audio_pcm(&self, token: u64, sample_rate: i32, channels: i32, pcm16: &[u8]) {
        let cb = self.current();
        if let Some(f) = cb.on_audio_pcm
            && sample_rate > 0
            && (1..=8).contains(&channels)
        {
            let mut core = self.core.lock().unwrap();
            if core.token != token || !core.outputs.audio(sample_rate as u32, channels as u8, pcm16.len()) {
                return;
            }
            drop(core);
            f(cb.ctx, token, sample_rate as u32, channels as u8, pcm16.as_ptr(), pcm16.len());
        }
    }

    fn on_route_changed(&self, token: u64, relay_only: bool) {
        self.emit_patch(
            RC_DOMAIN_SESSION,
            &json!({"token": token, "op": "route_changed", "relay_only": relay_only}).to_string(),
        );
    }

    fn on_privacy_screen_state(&self, token: u64, on: bool, error: &str, allowed: bool, physical: bool) {
        let Some(view) = self.privacy_report(token,on,allowed,physical) else { return };
        self.emit_patch(
            RC_DOMAIN_SECURITY,
            &json!({"token": token, "op": "privacy", "on": on, "error": error, "allowed": allowed, "physical": physical,"view":view}).to_string(),
        );
    }

    fn on_lock_state(&self, token: u64, locked: bool, can_unlock: bool) {
        let Some(view) = self.lock_report(token,locked,can_unlock) else { return };
        self.emit_patch(
            RC_DOMAIN_SECURITY,
            &json!({"token": token, "op": "lock_state", "locked": locked, "can_unlock": can_unlock,"view":view}).to_string(),
        );
    }

    fn on_unlock_result(&self, token: u64, ok: bool, reason: u8) {
        self.emit_patch(
            RC_DOMAIN_SECURITY,
            &json!({"token": token, "op": "unlock_result", "ok": ok, "reason": reason}).to_string(),
        );
    }

    fn on_file_pending(&self, json_str: &str) {
        self.emit_patch(RC_DOMAIN_FILES, &json!({"op": "pending", "data": json_str}).to_string());
    }

    fn on_file_transfers_updated(&self, json_str: &str) {
        let patch = self.ui.lock().unwrap().transfers(json_str);
        self.emit_patch(RC_DOMAIN_FILES, &patch.to_string());
    }

    fn on_relative_mouse(&self, token: u64, active: bool) {
        self.emit_patch(RC_DOMAIN_INPUT, &json!({"token": token, "op": "relative_mouse", "active": active}).to_string());
    }

    fn on_touch_capability(&self, token: u64, supported: bool) {
        self.emit_patch(RC_DOMAIN_INPUT, &json!({"token": token, "op": "touch_capability", "supported": supported}).to_string());
    }

    fn on_ime_target(&self, token: u64, seq: u32, field: u32) {
        let mut core = self.core.lock().unwrap();
        let effect = (core.token == token).then(|| core.input.target(seq, field)).flatten();
        drop(core);
        let mut patch = json!({"token": token, "op": "ime_target", "seq": seq, "field": field});
        if let Some(e) = effect { patch["auto_ime"] = e; }
        self.emit_patch(RC_DOMAIN_INPUT, &patch.to_string());
    }

    fn on_host_mac(&self, token: u64, mac: bool) {
        self.emit_patch(RC_DOMAIN_SESSION, &json!({"token": token, "op": "host_mac", "mac": mac}).to_string());
    }

    fn on_host_linux(&self, token: u64, linux: bool) {
        self.emit_patch(RC_DOMAIN_SESSION, &json!({"token": token, "op": "host_linux", "linux": linux}).to_string());
    }

    fn on_gamepad_rumble(&self, token: u64, slot: i32, large_motor: i32, small_motor: i32) {
        self.emit_patch(
            RC_DOMAIN_INPUT,
            &json!({"token": token, "op": "gamepad_rumble", "slot": slot, "large_motor": large_motor, "small_motor": small_motor}).to_string(),
        );
    }

    fn on_gamepad_driver_status(&self, token: u64, status: i32, error: &str) {
        self.emit_patch(
            RC_DOMAIN_INPUT,
            &json!({"token": token, "op": "gamepad_driver", "status": status, "error": error}).to_string(),
        );
    }

    fn on_clipboard(&self, token: u64, format: u8, data: &[u8]) {
        let Some(fp) =
            with_engine(|eng| eng.should_stage_remote_clipboard(token, format, data)).flatten()
        else {
            return;
        };
        let meta = json!({"format": format, "fingerprint": fp}).to_string();
        self.emit_binary(token, RC_BIN_CLIPBOARD, &meta, data);
    }

    fn on_video_frame(
        &self,
        token: u64,
        codec: i32,
        key: bool,
        width: i32,
        height: i32,
        host_us: i64,
        epoch: u32,
        frame: u32,
        data: &[u8],
    ) {
        let cb = self.current();
        if let Some(f) = cb.on_video_frame {
            let mut core = self.core.lock().unwrap();
            if core.token != token { return; }
            let Some(key) = core.outputs.video(codec, key, epoch, frame, data) else { return };
            drop(core);
            let meta = RcVideoFrameMeta {
                codec,
                key: u8::from(key),
                _pad: [0; 3],
                width,
                height,
                host_us,
                epoch,
                frame,
            };
            f(cb.ctx, token, &meta, data.as_ptr(), data.len());
        }
    }
}

#[derive(Clone)]
struct RuntimeState {
    engine: Arc<Engine>,
    callback: Arc<FfiCallback>,
}

static STATE: Mutex<Option<RuntimeState>> = Mutex::new(None);
static INIT_LOCK: Mutex<()> = Mutex::new(());
static PENDING_BROADCASTS: Mutex<Vec<Ipv4Addr>> = Mutex::new(Vec::new());

fn with_engine<R>(f: impl FnOnce(&Engine) -> R) -> Option<R> {
    with_runtime(|rt| f(&rt.engine))
}

fn with_runtime<R>(f: impl FnOnce(RuntimeState) -> R) -> Option<R> {
    let rt = STATE.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
    Some(f(rt))
}

fn input_guard(
    session: Option<std::sync::MutexGuard<'_, SessionCore>>,
    foreground: bool,
) -> Result<std::sync::MutexGuard<'_, SessionCore>, i32> {
    let core = session.ok_or(RC_ERR_STALE_TOKEN)?;
    if !core.input_available(foreground) { return Err(RC_ERR_REJECTED); }
    Ok(core)
}

fn with_remote_input(token: u64, f: impl FnOnce(&Engine, &mut input::Input) -> i32) -> i32 {
    with_runtime(|rt| match input_guard(rt.callback.session_guard(&rt.engine, token), rt.engine.in_foreground()) {
        Ok(mut core) => f(&rt.engine, &mut core.input),
        Err(e) => e,
    }).unwrap_or(RC_ERR_NOT_INIT)
}

unsafe fn read_utf8_cstr(ptr: *const c_char) -> Result<String, i32> {
    if ptr.is_null() {
        return Err(RC_ERR_INVALID_ARG);
    }
    unsafe { CStr::from_ptr(ptr) }
        .to_str()
        .map(str::to_owned)
        .map_err(|_| RC_ERR_INVALID_ARG)
}

unsafe fn read_bytes<'a>(ptr: *const u8, len: usize) -> Result<&'a [u8], i32> {
    if len == 0 {
        return Ok(&[]);
    }
    if ptr.is_null() {
        return Err(RC_ERR_INVALID_ARG);
    }
    Ok(unsafe { slice::from_raw_parts(ptr, len) })
}

// ============================================================================
// Control plane (3 entries)
// ============================================================================

/// # Safety
/// `config_json` must be a valid NUL-terminated UTF-8 C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_init(config_json: *const c_char, callbacks: RcCallbacksV2) -> i32 {
    ffi(|| RC_ERR_PANIC, || {
        let Ok(raw) = (unsafe { read_utf8_cstr(config_json) }) else {
            return RC_ERR_INVALID_ARG;
        };
        let Ok(cfg) = serde_json::from_str::<InitConfig>(&raw) else {
            return RC_ERR_INVALID_ARG;
        };
        if cfg.files_dir.trim().is_empty() {
            return RC_ERR_INVALID_ARG;
        }
        let limits = cfg.platform.clipboard_limits();
        let init_guard = INIT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let existing = {
            let guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
            guard.as_ref().map(|rt| (rt.engine.clone(), rt.callback.clone()))
        };
        if let Some((engine, callback)) = existing {
            callback.replace(callbacks, &engine);
            engine.set_clipboard_limits(limits);
            drop(init_guard);
            if let Some(lang) = cfg.lang.as_deref() {
                engine.set_language(lang);
            }
            engine.callback_replaced();
            callback.initial(&engine);
            return RC_OK;
        }
        if let Some(lang) = cfg.lang.as_deref() {
            i18n::set_lang(lang);
        }
        let cb = Arc::new(FfiCallback::new(callbacks));
        let Ok((eng, notices)) = Engine::start_deferred(
            PathBuf::from(cfg.files_dir),
            cfg.device_name,
            cb.clone(),
            cfg.audio_allowed,
        ) else {
            return RC_ERR_REJECTED;
        };
        eng.set_clipboard_limits(limits);
        let cached_bcasts = PENDING_BROADCASTS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if !cached_bcasts.is_empty() {
            eng.set_broadcast_addrs(cached_bcasts);
        }
        let engine = Arc::new(eng);
        {
            let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
            *guard = Some(RuntimeState {
                engine: engine.clone(),
                callback: cb.clone(),
            });
        }
        drop(init_guard);
        for msg in notices {
            engine.emit_notice(&msg);
        }
        cb.initial(&engine);
        engine.refresh_devices();
        RC_OK
    })
}

/// # Safety
/// `req_json` must be a valid NUL-terminated UTF-8 C string.
/// The returned pointer must be freed via `rc_string_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_dispatch_json(req_json: *const c_char) -> *mut c_char {
    ffi(
        || out(r#"{"ok":false,"error":"panic"}"#),
        || {
            let Ok(raw) = (unsafe { read_utf8_cstr(req_json) }) else {
                return out(r#"{"ok":false,"error":"invalid utf8 or null"}"#);
            };
            if let Ok(pre) = serde_json::from_str::<PreInitCommand>(&raw) {
                let resp = match pre {
                    PreInitCommand::DockIconLayout { width, height, pixels, format, fit, canvas } =>
                        media::dock_layout(width, height, pixels, format, fit, canvas.unwrap_or(width.max(height))),
                    PreInitCommand::ParseQr { raw } => match qr_pairing::extract_code(&raw) {
                        Some(QrPayload::Invite(code)) => {
                            json!({"ok": true, "kind": "invite", "code": code})
                        }
                        Some(QrPayload::EasyTierRoom(code)) => {
                            json!({"ok": true, "kind": "easytier_room", "code": code})
                        }
                        None => json!({"ok": false, "error": "unrecognized qr payload"}),
                    },
                    PreInitCommand::ParseHostPort { input } => {
                        match qr_pairing::parse_host_port(&input) {
                            Some((host, port)) => json!({"ok": true, "host": host, "port": port}),
                            None => json!({"ok": false, "error": "invalid host:port"}),
                        }
                    }
                    PreInitCommand::NormalizeAlias { alias } => {
                        json!({"ok": true, "alias": qr_pairing::normalize_alias(&alias)})
                    }
                    PreInitCommand::Room(cmd) => cmd.run(),
                    PreInitCommand::SetDnsServers { csv } => {
                        let ips: Vec<IpAddr> = csv
                            .split(|c: char| c == ',' || c.is_whitespace())
                            .map(str::trim)
                            .filter_map(|s| s.parse::<IpAddr>().ok())
                            .collect();
                        let changed = net_util::set_ohos_dns_servers(ips);
                        if changed {
                            with_engine(|eng| eng.network_changed());
                        }
                        json!({"ok": true, "changed": changed})
                    }
                    PreInitCommand::SetBroadcasts { csv } => {
                        let addrs: Vec<Ipv4Addr> = csv
                            .split(|c: char| c == ',' || c.is_whitespace())
                            .map(str::trim)
                            .filter_map(|s| s.parse::<Ipv4Addr>().ok())
                            .collect();
                        *PENDING_BROADCASTS.lock().unwrap_or_else(|e| e.into_inner()) = addrs.clone();
                        with_engine(|eng| eng.set_broadcast_addrs(addrs));
                        json!({"ok": true})
                    }
                    PreInitCommand::SetLocalSubnets { csv } => {
                        let changed = net_util::set_local_v4_subnets(&csv);
                        json!({"ok": true, "changed": changed})
                    }
                    PreInitCommand::OnForeground {} => {
                        if with_runtime(|rt| { rt.engine.on_foreground(); rt.callback.emit_view(&rt.engine); }).is_some()
                            { json!({"ok":true}) } else { json!({"ok":false,"error":"not initialized"}) }
                    }
                    PreInitCommand::OnBackground {} => {
                        if with_runtime(|rt| {
                            let mut c = rt.callback.core.lock().unwrap();
                            c.stop_surface(&rt.engine);
                            if c.input.modifiers_down() { rt.engine.release_session_input(c.token); }
                            c.input.suspend();
                            drop(c);
                            rt.engine.on_background();
                            rt.callback.emit_view(&rt.engine);
                        }).is_some() { json!({"ok":true}) } else {json!({"ok":false,"error":"not initialized"})}
                    }
                    PreInitCommand::Disconnect {} | PreInitCommand::UiDisconnect { .. } => {
                        let token = if let PreInitCommand::UiDisconnect { token } = pre {Some(token)} else {None};
                        with_runtime(|rt| {
                            if !rt.engine.disconnect_current(token) { return json!({"ok":false,"error":"stale token"}); }
                            let mut core = rt.callback.core.lock().unwrap();
                            if token.is_none_or(|t| t==core.token) { *core = SessionCore::default(); }
                            drop(core);
                            rt.callback.emit_view(&rt.engine);
                            json!({"ok":true})
                        }).unwrap_or_else(||json!({"ok":false,"error":"not initialized"}))
                    }
                    PreInitCommand::Shutdown {} => {
                        PENDING_BROADCASTS.lock().unwrap_or_else(|e| e.into_inner()).clear();
                        let prev = STATE.lock().unwrap_or_else(|e| e.into_inner()).take();
                        if let Some(rt) = prev {
                            rt.engine.disconnect();
                        }
                        json!({"ok": true})
                    }
                };
                return out(&resp.to_string());
            }
            if let Some(reply) = ui_state::dispatch(&raw) {
                return out(&reply.to_string());
            }
            if let Ok(cmd) = serde_json::from_str::<rpc::PrefsCommand>(&raw) {
                let reply = with_runtime(|rt| match cmd.run(&rt.engine) {
                    Ok((reply,patch)) => {
                        if let Some(p) = patch {
                            let scales = rt.engine.input_scales();
                            if let Some(surface) = rt.callback.core.lock().unwrap().surface.as_mut() {
                                surface.set_input_scales(scales);
                            }
                            rt.callback.emit_patch(RC_DOMAIN_UI,&p.to_string());
                        }
                        reply
                    }
                    Err(e) => json!({"ok":false,"error":e.to_string()}),
                }).unwrap_or_else(|| json!({"ok":false,"error":"not initialized"}));
                return out(&reply.to_string());
            }
            if let Ok(bind) = serde_json::from_str::<surface::Bind>(&raw) {
                let (token, config) = match bind {
                    surface::Bind::InputSurface { token, config } => (token, config),
                    surface::Bind::InputSurfaceView { token, view, vkbm_rect, probe_blocked } => {
                        let status = surface::route(token, None, |s, send| {
                            s.update_view(view, vkbm_rect, send)?;
                            s.probe_blocked = probe_blocked;
                            Ok(())
                        })
                            .err().unwrap_or(RC_OK);
                        return out(&json!({"ok":status == RC_OK,"status":status}).to_string());
                    }
                    surface::Bind::InputSurfaceBrake { token } => {
                        let status = surface::route(token, None, |s, send| { s.brake(send); Ok(()) }).err().unwrap_or(RC_OK);
                        return out(&json!({"ok":status == RC_OK,"status":status}).to_string());
                    }
                    surface::Bind::InputSurfaceSnapshot { token } => {
                        let r = surface::route(token, None, |s, _| Ok(s.snapshot()));
                        return out(&match r {
                            Ok(snapshot) => json!({"ok":true,"snapshot":snapshot}),
                            Err(status) => json!({"ok":false,"status":status}),
                        }.to_string());
                    }
                    surface::Bind::InputSurfaceCursor { token, now_ms, action } => {
                        let r = surface::route(token, None, |s, send| s.cursor_action(now_ms, action, send));
                        return out(&match r {
                            Ok(()) => json!({"ok":true}),
                            Err(status) => json!({"ok":false,"status":status}),
                        }.to_string());
                    }
                };
                let result = with_runtime(|rt| {
                    let scales = rt.engine.input_scales();
                    rt.callback.session(&rt.engine, token, |c| {
                        if config.is_some() && !c.input_available(rt.engine.in_foreground()) { return RC_ERR_REJECTED; }
                        let mut surface = match config.map(surface::Surface::new).transpose() {
                            Ok(s) => s, Err(e) => return e,
                        };
                        if let Some(s) = surface.as_mut() { s.set_input_scales(scales); }
                        c.stop_surface(&rt.engine);
                        c.surface = surface;
                        RC_OK
                    }).unwrap_or(RC_ERR_STALE_TOKEN)
                }).unwrap_or(RC_ERR_NOT_INIT);
                return out(&json!({"ok":result==RC_OK,"status":result}).to_string());
            }
            // Local draft and test-key commands get only UI ownership, never a wire session.
            if let Ok(cmd) = serde_json::from_str::<editor::Command>(&raw) {
                let reply = with_runtime(|rt| {
                    let app = rt.engine.app_state();
                    let owner = app.session().map(|s| s.token.get());
                    rt.callback.editors.lock().unwrap().command(owner, cmd)
                }).unwrap_or_else(|| json!({"ok":false,"error":"not initialized"}));
                return out(&reply.to_string());
            }
            if let Ok(cmd) = serde_json::from_str::<input::Command>(&raw) {
                let token = cmd.token();
                let result = with_runtime(|rt| {
                    if !rt.engine.in_foreground() { return json!({"ok":false,"error":"background"}); }
                    rt.callback.session(&rt.engine, token, |c| {
                        if c.connected { c.input.command(cmd) } else { json!({"ok":false,"error":"not connected"}) }
                    })
                        .unwrap_or_else(|| json!({"ok":false,"error":"stale token"}))
                }).unwrap_or_else(|| json!({"ok":false,"error":"not initialized"}));
                return out(&result.to_string());
            }
            match with_engine(|eng| rpc::dispatch_json(eng, &raw)) {
                Some(resp) => out(&resp),
                None => out(r#"{"ok":false,"error":"not initialized"}"#),
            }
        },
    )
}

/// # Safety
/// `ptr` must be null or a pointer previously returned by `rc_dispatch_json`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_string_free(ptr: *mut c_char) {
    ffi(|| (), || unsafe { free_c_string(ptr) });
}

// ============================================================================
// Zero-JSON hot paths (11 entries)
// ============================================================================

/// # Safety
/// If `count > 0`, `contacts` must point to `count` valid `RcTouchContact` items.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_feed_touch(
    token: u64,
    contacts: *const RcTouchContact,
    count: usize,
    now_ms: i64,
) -> i32 {
    ffi(|| RC_ERR_PANIC, || {
        if token == 0 {
            return RC_ERR_STALE_TOKEN;
        }
        if count > MAX_TOUCH_CONTACTS || (count > 0 && contacts.is_null()) {
            return RC_ERR_INVALID_ARG;
        }
        let slice = if count == 0 {
            &[]
        } else {
            unsafe { slice::from_raw_parts(contacts, count) }
        };
        let local = slice.first().is_some_and(|c| c.phase & 0x80 != 0);
        let mut out_contacts = Vec::with_capacity(slice.len());
        for c in slice {
            if (c.phase & 0x80 != 0) != local { return RC_ERR_INVALID_ARG; }
            let Ok(phase) = (c.phase & 0x7f).try_into() else {
                return RC_ERR_INVALID_ARG;
            };
            out_contacts.push(TouchContact {
                id: c.id,
                phase,
                x: c.x,
                y: c.y,
            });
        }
        let Ok(frame) = TouchFrame::new(out_contacts) else {
            return RC_ERR_INVALID_ARG;
        };
        if local {
            return surface::route(token, None, |s,send| s.touch(&frame, now_ms, send)).map_or_else(|e|e,|_|RC_OK);
        }
        with_remote_input(token, |eng, _| {
            eng.send_session_touch_frame(token, frame);
            RC_OK
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_feed_stylus(
    token: u64,
    phase: u8,
    x: u16,
    y: u16,
    pressure: u16,
    tilt_x: i8,
    tilt_y: i8,
    flags: u8,
    now_ms: i64,
) -> i32 {
    ffi(|| RC_ERR_PANIC, || {
        if token == 0 {
            return RC_ERR_STALE_TOKEN;
        }
        if phase & 0x80 != 0 {
            use rc_mobile::input::gesture::{PenPhase,Pen,Point};
            let phase = match phase & 0x7f { 1=>PenPhase::Down, 2=>PenPhase::Move, 3=>PenPhase::Up, 4=>PenPhase::Cancel, _=>return RC_ERR_INVALID_ARG };
            let p = Pen{id:0,phase,at:Point::new(f32::from(x)/65535.,f32::from(y)/65535.),pressure:f32::from(pressure)/1024.,
                       tilt_x:i16::from(tilt_x),tilt_y:i16::from(tilt_y),flags};
            return surface::route(token, None, |s,send|s.pen(p,now_ms,send)).map_or_else(|e|e,|_|RC_OK);
        }
        with_remote_input(token, |eng, _| {
            if eng.send_session_pen(token, phase, x, y, pressure, tilt_x, tilt_y, flags) { RC_OK } else { RC_ERR_STALE_TOKEN }
        })
    })
}

fn promote_mouse_modifiers(
    input: &mut input::Input, kind: u8, dx: i16, dy: i16, key: impl FnMut(u16, bool),
) {
    if kind == RC_MOUSE_BUTTON_DOWN
        || (kind == RC_MOUSE_WHEEL_V && dy != 0)
        || (kind == RC_MOUSE_WHEEL_H && dx != 0)
    {
        input.promote_pointer_modifiers(key);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_feed_mouse(
    token: u64,
    kind: u8,
    x: u16,
    y: u16,
    buttons: u8,
    dx: i16,
    dy: i16,
    _now_ms: i64,
) -> i32 {
    ffi(|| RC_ERR_PANIC, || {
        if token == 0 {
            return RC_ERR_STALE_TOKEN;
        }
        with_remote_input(token, |eng, input| {
            promote_mouse_modifiers(input, kind, dx, dy, |scan, down| {
                eng.send_session_key(token, scan, down);
            });
            let matched = match kind {
                RC_MOUSE_MOVE => eng.send_session_mouse_move(token, x, y),
                RC_MOUSE_BUTTON_DOWN => eng.send_session_mouse_button(token, buttons, true),
                RC_MOUSE_BUTTON_UP => eng.send_session_mouse_button(token, buttons, false),
                RC_MOUSE_WHEEL_V => eng.send_session_wheel(token, dy, false),
                RC_MOUSE_WHEEL_H => eng.send_session_wheel(token, dx, true),
                RC_MOUSE_DELTA => eng.send_session_mouse_delta(token, dx, dy),
                _ => return RC_ERR_INVALID_ARG,
            };
            if matched { RC_OK } else { RC_ERR_STALE_TOKEN }
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_feed_key(token: u64, scan: u16, down: u8) -> i32 {
    ffi(|| RC_ERR_PANIC, || {
        if token == 0 {
            return RC_ERR_STALE_TOKEN;
        }
        with_remote_input(token, |eng, _| {
            if eng.send_session_key(token, scan, down != 0) { RC_OK } else { RC_ERR_STALE_TOKEN }
        })
    })
}

/// # Safety
/// If `len > 0`, `utf8_ptr` must point to `len` valid UTF-8 bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_feed_text(token: u64, utf8_ptr: *const u8, len: usize) -> i32 {
    ffi(|| RC_ERR_PANIC, || {
        if token == 0 {
            return RC_ERR_STALE_TOKEN;
        }
        let Ok(bytes) = (unsafe { read_bytes(utf8_ptr, len) }) else {
            return RC_ERR_INVALID_ARG;
        };
        let Ok(text) = std::str::from_utf8(bytes) else {
            return RC_ERR_INVALID_ARG;
        };
        with_remote_input(token, |eng, _| {
            if eng.send_session_text(token, text) { RC_OK } else { RC_ERR_STALE_TOKEN }
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_feed_gamepad(
    token: u64,
    slot: u8,
    active_mask: u8,
    xinput_mask: u16,
    lt: u8,
    rt: u8,
    lx: i16,
    ly: i16,
    rx: i16,
    ry: i16,
) -> i32 {
    ffi(|| RC_ERR_PANIC, || {
        if token == 0 {
            return RC_ERR_STALE_TOKEN;
        }
        if slot > 3 || (active_mask != RC_GAMEPAD_MASK_UNAVAILABLE && active_mask > 0x0f) {
            return RC_ERR_INVALID_ARG;
        }
        let state = GamepadState {
            slot,
            active_mask,
            buttons: xinput_mask,
            lt,
            rt,
            lx,
            ly,
            rx,
            ry,
        };
        with_remote_input(token, |eng, input| {
            if eng.send_session_gamepad_state(token, input.gamepad(state)) { RC_OK } else { RC_ERR_STALE_TOKEN }
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_feed_gyro(
    token: u64,
    gx: f32,
    gy: f32,
    gz: f32,
    dt_sec: f32,
    rot: u8,
) -> i32 {
    ffi(|| RC_ERR_PANIC, || {
        if token == 0 {
            return RC_ERR_STALE_TOKEN;
        }
        if !(gx.is_finite() && gy.is_finite() && gz.is_finite() && dt_sec.is_finite() && dt_sec >= 0.0) {
            return RC_ERR_INVALID_ARG;
        }
        with_remote_input(token, |eng, input| match input.gyro([gx, gy, gz], dt_sec, rot) {
            Ok(input::GyroOutput::Idle) => RC_OK,
            Ok(input::GyroOutput::Mouse([dx,dy])) if eng.send_session_mouse_delta(token, dx, dy) => RC_OK,
            Ok(input::GyroOutput::Pad(pad)) if eng.send_session_gamepad_state(token,pad) => RC_OK,
            Ok(_) => RC_ERR_STALE_TOKEN,
            Err(code) => code,
        })
    })
}

/// # Safety
/// `out_effects` must be a valid non-null writable pointer to `RcFrameEffects`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_tick_frame(
    token: u64,
    now_ms: i64,
    out_effects: *mut RcFrameEffects,
) -> i32 {
    ffi(|| RC_ERR_PANIC, || {
        if token == 0 {
            return RC_ERR_STALE_TOKEN;
        }
        if out_effects.is_null() {
            return RC_ERR_INVALID_ARG;
        }
        // Only a live, input-ready native surface can tick without a Rust binding.
        let native = RcFrameEffects { viewport_scale: 1., ..Default::default() };
        let effects = match surface::route(token, Some(native), |s, send| s.tick(now_ms, send)) {
            Ok(effects) => effects,
            Err(e) => return e,
        };
        unsafe { *out_effects = effects; }
        RC_OK
    })
}

/// # Safety
/// If `len > 0`, `utf8_ptr` must point to `len` valid bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_ime_event(
    token: u64,
    kind: u8,
    utf8_ptr: *const u8,
    len: usize,
) -> i32 {
    ffi(|| RC_ERR_PANIC, || {
        if token == 0 {
            return RC_ERR_STALE_TOKEN;
        }
        let Ok(bytes) = (unsafe { read_bytes(utf8_ptr, len) }) else {
            return RC_ERR_INVALID_ARG;
        };
        if (RC_IME_PREEDIT..=RC_IME_SEND_DRAFT_ENTER).contains(&kind) {
            use rc_mobile::input::keyboard::{ImeEdit, ImeEffect};
            let Some((prefix, rest)) = bytes.split_at_checked(8) else { return RC_ERR_INVALID_ARG };
            let generation = u64::from_le_bytes(prefix.try_into().unwrap());
            let Ok(text) = std::str::from_utf8(rest) else { return RC_ERR_INVALID_ARG };
            let edit = match kind {
                RC_IME_PREEDIT => ImeEdit::Preedit(text),
                RC_IME_FINALIZE => ImeEdit::Commit(text),
                RC_IME_SEND_DRAFT | RC_IME_SEND_DRAFT_ENTER => ImeEdit::SendDraft { committed: text, enter: kind == RC_IME_SEND_DRAFT_ENTER },
                RC_IME_CANCEL_COMPOSITION if rest.is_empty() => ImeEdit::CancelComposition,
                RC_IME_BACKSPACE if rest.is_empty() => ImeEdit::Backspace,
                RC_IME_ENTER if rest.is_empty() => ImeEdit::Enter,
                _ => return RC_ERR_INVALID_ARG,
            };
            return with_runtime(|rt| {
                let eng = &rt.engine;
                if !eng.in_foreground() { return RC_ERR_REJECTED; }
                let result = rt.callback.session(eng, token, |c| {
                    if !c.connected { return Ok(false); }
                    let tap = |scan| eng.send_session_key(token, scan, true) && eng.send_session_key(token, scan, false);
                    match c.input.ime_edit(generation, edit) {
                        ImeEffect::None => Ok(true),
                        ImeEffect::Text { text, enter } => Ok(rc_mobile::input::keyboard::send_committed(
                            text, enter, c.input.shift_down(),
                            |run| eng.send_session_text(token, run),
                            |scan, down| eng.send_session_key(token, scan, down),
                        )),
                        ImeEffect::Backspace => Ok(tap(0x0e)),
                        ImeEffect::Enter => Ok(tap(0x1c)),
                        // The active native keyboard layout resolves characters to scan codes.
                        ImeEffect::ChordText(text) => Err(text),
                    }
                });
                match result {
                    Some(Ok(true)) => RC_OK,
                    Some(Err(text)) => {
                        rt.callback.emit_patch(RC_DOMAIN_INPUT, &json!({"op":"ime_chord_text","token":token,"generation":generation,"text":text}).to_string());
                        RC_OK
                    }
                    _ => RC_ERR_STALE_TOKEN,
                }
            }).unwrap_or(RC_ERR_NOT_INIT);
        }
        match kind {
            RC_IME_TAP_UP | RC_IME_PROBE => {
                let Some((seq, anchor)) = input::tap_payload(kind, bytes) else { return RC_ERR_INVALID_ARG };
                with_remote_input(token, |eng, input| {
                    if let Some(p) = anchor { input.probe(seq, p.x, p.y); }
                    if kind == RC_IME_TAP_UP {
                        eng.ime_tap_up(token, seq);
                    } else {
                        let p = anchor.expect("probe requires coordinates");
                        eng.ime_probe(token, seq, p.x, p.y);
                    }
                    RC_OK
                })
            }
            RC_IME_COMMIT_TEXT => match std::str::from_utf8(bytes) {
                Ok(text) => with_remote_input(token, |eng, _| {
                    if eng.send_session_text(token, text) { RC_OK } else { RC_ERR_STALE_TOKEN }
                }),
                Err(_) => RC_ERR_INVALID_ARG,
            },
            _ => RC_ERR_INVALID_ARG,
        }
    })
}

/// # Safety
/// If `len > 0`, `ptr` must point to `len` valid bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_send_clipboard(
    token: u64,
    mime_kind: u8,
    ptr: *const u8,
    len: usize,
    manual: u8,
) -> i32 {
    ffi(|| RC_ERR_PANIC, || {
        if token == 0 {
            return RC_ERR_STALE_TOKEN;
        }
        let Ok(bytes) = (unsafe { read_bytes(ptr, len) }) else {
            return RC_ERR_INVALID_ARG;
        };
        if bytes.is_empty() {
            return RC_ERR_INVALID_ARG;
        }
        match with_engine(|eng| eng.send_clipboard_checked(token, mime_kind, bytes.to_vec(), manual != 0)) {
            Some(true) => RC_OK,
            Some(false) => RC_ERR_REJECTED,
            None => RC_ERR_NOT_INIT,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_report_media(
    token: u64,
    kind: u8,
    pts_or_rate: i64,
    w: i32,
    h: i32,
) -> i32 {
    ffi(|| RC_ERR_PANIC, || {
        if (RC_MEDIA_VIDEO_OPEN..=RC_MEDIA_AUDIO_DISCARDED).contains(&kind) {
            return with_runtime(|rt| {
                let eng = &rt.engine;
                let result = rt.callback.session(eng, token, |c| {
                    if kind == RC_MEDIA_VIDEO_POLL {
                        return c.outputs.need_key(pts_or_rate).map_or((RC_ERR_REJECTED,false),|due|(RC_OK,due));
                    }
                    (c.outputs.report(kind, pts_or_rate, w, h), false)
                });
                match result {
                    Some((_, true)) if !eng.request_session_keyframe(token) => RC_ERR_STALE_TOKEN,
                    Some((status, _)) => status,
                    None => RC_ERR_STALE_TOKEN,
                }
            }).unwrap_or(RC_ERR_NOT_INIT);
        }
        match kind {
            RC_MEDIA_KEYFRAME_REQUEST | RC_MEDIA_FALLBACK_H264 => {
                if token == 0 {
                    return RC_ERR_STALE_TOKEN;
                }
            }
            RC_MEDIA_HEVC_SUPPORT => {}
            _ => return RC_ERR_INVALID_ARG,
        }
        let res = with_engine(|eng| match kind {
            RC_MEDIA_KEYFRAME_REQUEST => {
                if eng.request_session_keyframe(token) {
                    RC_OK
                } else {
                    RC_ERR_STALE_TOKEN
                }
            }
            RC_MEDIA_FALLBACK_H264 => {
                if eng.fallback_to_h264(token) {
                    RC_OK
                } else {
                    RC_ERR_STALE_TOKEN
                }
            }
            RC_MEDIA_HEVC_SUPPORT => {
                eng.set_hevc_supported(pts_or_rate != 0);
                RC_OK
            }
            _ => RC_ERR_INVALID_ARG,
        });
        res.unwrap_or(RC_ERR_NOT_INIT)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;
    use std::sync::atomic::{AtomicUsize, Ordering};

    pub(super) static TEST_LOCK: Mutex<()> = Mutex::new(());

    pub(super) fn dispatch(req: &str) -> serde_json::Value {
        let c = CString::new(req).unwrap();
        let ptr = unsafe { rc_dispatch_json(c.as_ptr()) };
        assert!(!ptr.is_null());
        let out_str = unsafe { CStr::from_ptr(ptr) }.to_str().unwrap().to_owned();
        unsafe { rc_string_free(ptr) };
        serde_json::from_str(&out_str).unwrap()
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "rc-mobile-ffi-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    #[test]
    fn gyro_and_keyboard_are_session_local_and_suspend_clears_state() {
        use rc_mobile::input::keyboard::{ImeEdit,ImeEffect};
        let mut i = input::Input::default();
        let cmd = |v| serde_json::from_value(v).unwrap();
        let enable = || cmd(json!({"op":"set_gyro","token":9,"mode":"mouse","sensitivity":1.}));
        assert_eq!(i.command(enable())["ok"],true);
        assert_eq!(i.gyro([0.,-1.,0.],0.01,0),Ok(input::GyroOutput::Mouse([4,0])));
        let pad=GamepadState {slot:0,active_mask:1,buttons:1,lx:42,..Default::default()};
        i.gamepad(pad);
        i.command(cmd(json!({"op":"set_gyro","token":9,"mode":{"right_stick":{"slot":0}},"sensitivity":1.})));
        let Ok(input::GyroOutput::Pad(moved))=i.gyro([0.,-1.,0.],0.01,0) else {panic!("no stick report")};
        assert_eq!((moved.active_mask,moved.buttons,moved.lx,moved.rx),(1,1,42,328));
        let unplug=i.gamepad(GamepadState{active_mask:0,..pad});
        assert_eq!(unplug,GamepadState::default());
        assert_eq!(i.gyro([0.,-1.,0.],0.01,0),Err(RC_ERR_REJECTED));
        let legacy=i.gamepad(GamepadState{active_mask:RC_GAMEPAD_MASK_UNAVAILABLE,..pad});
        assert_eq!(legacy.active_mask,1);
        assert_eq!(i.gyro([0.,-1.,0.],0.01,0),Err(RC_ERR_REJECTED));
        let configure = cmd(json!({"op":"modifier_setup","token":9,"lock_window_ms":320,"meta_taps_start":false}));
        i.command(configure);
        let go = i.command(cmd(json!({"op":"ime_transition","token":9,"intent":"open_direct"})))["generation"].as_u64().unwrap();
        i.command(cmd(json!({"op":"modifier_action","token":9,"action":{"kind":"lock","key":"ctrl"}})));
        assert_eq!(i.ime_edit(go,ImeEdit::Commit("a")),ImeEffect::ChordText("a"));
        i.command(cmd(json!({"op":"auto_ime_setup","token":9,"enabled":true,"bar_open":false})));
        i.probe(7,0.3,0.2);
        assert!(i.target(8,4).is_none());
        assert_eq!(i.target(7,4).unwrap()["opened_bar"],true);
        i.suspend();
        assert_eq!(i.gyro([0.,-1.,0.],0.01,0),Err(RC_ERR_REJECTED));
        i.command(cmd(json!({"op":"ime_transition","token":9,"intent":"open_direct"})));
        assert_eq!(i.ime_edit(go,ImeEdit::Commit("stale")),ImeEffect::None);
        let mut editors = editor::Editors::default();
        let mut edit = |action| editors.command(serde_json::from_value(json!({"op":"vkbm_edit","token":9,"action":action})).unwrap());
        edit(json!({"kind":"open","controls":[]}));
        assert_eq!(edit(json!({"kind":"add","control":"key"}))["controls"][0]["id"],"key1");
        assert_eq!(edit(json!({"kind":"undo"}))["controls"],json!([]));
    }

    #[test]
    fn gesture_and_virtual_keyboard_surface_drive_real_tick_effects() {
        use rc_mobile::input::virtual_kbm as v;
        use rc_proto::proto::TouchPhase;
        let mut button=v::Control::new("key1",v::Kind::Key,v::Point(50.,50.));
        button.trigger=v::Trigger::Turbo;
        let profile=v::Profile{id:"test".into(),camera:v::Camera::Passthrough,sensitivity:1.,blank_left:false,landscape:vec![button],portrait:vec![]};
        let cfg=serde_json::from_value(json!({
            "mode":"direct","density":1,"slop":8,"pinch_slop":0,"profile":profile,
            "view":{"size":{"x":800,"y":400},"video":{"x":800,"y":400},"pan":{"x":0,"y":0},
                    "zoom":2,"ime_lift_y":0,"cursor":{"x":0.5,"y":0.5},"precision_hover":false}
        })).unwrap();
        let mut surface=surface::Surface::new(cfg).unwrap();
        let frame=|x,y,phase|TouchFrame::new(vec![TouchContact{id:0,phase,x,y}]).unwrap();
        let mut events=Vec::new();
        surface.touch(&frame(32767,32767,TouchPhase::Down),10,&mut |e|events.push(e)).unwrap();
        assert!(events.iter().any(|e|matches!(e,surface::Event::Key(0x39,true))));
        let tick=surface.tick(11,&mut |e|events.push(e)).unwrap();
        assert_ne!(tick.haptics_cue,0);
        assert!(tick.next_deadline_ms>11);
        surface.tick(tick.next_deadline_ms,&mut |e|events.push(e)).unwrap();
        assert!(events.iter().any(|e|matches!(e,surface::Event::Key(0x39,false))));
        surface.touch(&frame(32767,32767,TouchPhase::Up),200,&mut |_|{}).unwrap();
        surface.touch(&frame(8000,8000,TouchPhase::Down),300,&mut |_|{}).unwrap();
        surface.touch(&frame(15000,8000,TouchPhase::Move),320,&mut |_|{}).unwrap();
        let view=surface.tick(321,&mut |_|{}).unwrap();
        assert!(view.viewport_pan_x>0.);
        assert_eq!(view.viewport_scale,2.);
        assert!(surface.tick(319,&mut |_|{}).is_err());
    }

    #[test]
    fn pinch_lift_absorption_via_update_view_does_not_double_jump() {
        use rc_proto::proto::TouchPhase;
        let cfg = serde_json::from_value(json!({
            "mode":"direct","density":1,"slop":8,"pinch_slop":0,
            "view":{"size":{"x":400,"y":800},"video":{"x":400,"y":225},"pan":{"x":0,"y":0},
                    "zoom":2.0,"ime_lift_y":-200.0,"cursor":{"x":0.5,"y":0.5},"precision_hover":false}
        })).unwrap();
        let mut s = surface::Surface::new(cfg).unwrap();
        let two = |p: TouchPhase, x0: u16, y0: u16, x1: u16, y1: u16| TouchFrame::new(vec![
            TouchContact { id: 0, phase: p, x: x0, y: y0 },
            TouchContact { id: 1, phase: p, x: x1, y: y1 },
        ]).unwrap();
        // Start 2-finger pinch (spread increases past pinch_slop)
        s.touch(&two(TouchPhase::Down, 25000, 32767, 40000, 32767), 0, &mut |_| {}).unwrap();
        s.touch(&two(TouchPhase::Move, 20000, 32767, 45000, 32767), 16, &mut |_| {}).unwrap();
        s.touch(&two(TouchPhase::Move, 18000, 32767, 47000, 32767), 32, &mut |_| {}).unwrap();
        let fx1 = s.tick(33, &mut |_| {}).unwrap();
        // Host absorbs ime_lift_y (-200) into pan.y and clears ime_lift_y to 0.
        let absorbed_pan_y = fx1.viewport_pan_y - 200.0;
        let absorbed_view = serde_json::from_value(json!({
            "size":{"x":400,"y":800},"video":{"x":400,"y":225},
            "pan":{"x":fx1.viewport_pan_x,"y":absorbed_pan_y},
            "zoom":fx1.viewport_scale,"ime_lift_y":0.0,
            "cursor":{"x":0.5,"y":0.5},"precision_hover":false
        })).unwrap();
        s.update_view(absorbed_view, None, &mut |_| {}).unwrap();
        // Next frame with stationary fingers must NOT jump by another -200.
        s.touch(&two(TouchPhase::Move, 18000, 32767, 47000, 32767), 48, &mut |_| {}).unwrap();
        let fx2 = s.tick(49, &mut |_| {}).unwrap();
        assert!((fx2.viewport_pan_y - absorbed_pan_y).abs() < 0.5,
            "expected no jump after lift absorption: got {}, expected {}", fx2.viewport_pan_y, absorbed_pan_y);
    }

    #[test]
    fn set_scroll_speed_pct_updates_live_bound_surface_without_rebind() {
        use rc_proto::proto::TouchPhase;
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _ = dispatch(r#"{"op":"shutdown"}"#);
        let dir = std::env::temp_dir().join(format!("rc-ffi-scroll-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cfg_str = CString::new(json!({
            "platform":"android","files_dir":dir,"device_name":"test"
        }).to_string()).unwrap();
        assert_eq!(unsafe { rc_init(cfg_str.as_ptr(), RcCallbacksV2::default()) }, RC_OK);
        let surf_cfg = || serde_json::from_value(json!({
            "mode":"trackpad","density":1,"slop":8,"pinch_slop":0,
            "view":{"size":{"x":1000,"y":1000},"video":{"x":1000,"y":1000},"pan":{"x":0,"y":0},
                    "zoom":1,"ime_lift_y":0,"cursor":{"x":0.5,"y":0.5},"precision_hover":false}
        })).unwrap();
        let scroll_sum = |s: &mut surface::Surface| -> i32 {
            let f = |phase, y| TouchFrame::new(vec![
                TouchContact{id:0, phase, x:20000, y},
                TouchContact{id:1, phase, x:30000, y},
            ]).unwrap();
            let mut sum = 0i32;
            let mut push = |e: surface::Event| if let surface::Event::Wheel(d, false) = e { sum += d as i32; };
            s.touch(&f(TouchPhase::Down, 32768), 0, &mut push).unwrap();
            s.touch(&f(TouchPhase::Move, 30000), 16, &mut push).unwrap();
            s.touch(&f(TouchPhase::Move, 26000), 32, &mut push).unwrap();
            s.touch(&f(TouchPhase::Up, 26000), 48, &mut push).unwrap();
            sum
        };
        let mut baseline = surface::Surface::new(surf_cfg()).unwrap();
        let base_units = scroll_sum(&mut baseline);
        assert_ne!(base_units, 0);
        with_runtime(|rt| {
            rt.callback.core.lock().unwrap().surface = Some(surface::Surface::new(surf_cfg()).unwrap());
        });
        assert_eq!(
            dispatch(r#"{"op":"migrate_mobile_prefs","source":"android","peers":[],"values":{}}"#)["ok"],
            true
        );
        let resp = dispatch(r#"{"op":"set_mobile_pref","setting":{"scroll_speed_pct":200}}"#);
        assert_eq!(resp["ok"], true, "set_mobile_pref failed: {resp}");
        let live_units = with_runtime(|rt| {
            scroll_sum(rt.callback.core.lock().unwrap().surface.as_mut().unwrap())
        }).unwrap();
        assert!((live_units - base_units * 2).abs() <= 2, "expected ~2x ({}) got {}", base_units * 2, live_units);
        let _ = dispatch(r#"{"op":"shutdown"}"#);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ffi_media_callbacks_admit_until_actual_presentation_and_pcm_consumption() {
        static VIDEO:AtomicUsize=AtomicUsize::new(0);
        static AUDIO:AtomicUsize=AtomicUsize::new(0);
        extern "C" fn video(_: *mut c_void,_:u64,_:*const RcVideoFrameMeta,_:*const u8,_:usize){VIDEO.fetch_add(1,Ordering::SeqCst);}
        extern "C" fn audio(_: *mut c_void,_:u64,_:u32,_:u8,_:*const u8,_:usize){AUDIO.fetch_add(1,Ordering::SeqCst);}
        let cb=FfiCallback::new(RcCallbacksV2{on_video_frame:Some(video),on_audio_pcm:Some(audio),..Default::default()});
        cb.core.lock().unwrap().token=7;
        let report=|kind,sink,w,h|cb.core.lock().unwrap().outputs.report(kind,sink,w,h);
        assert_eq!(report(RC_MEDIA_VIDEO_OPEN,1,0,0),RC_OK);
        let send=|token,frame,data:&[u8]|cb.on_video_frame(token,0,false,32,32,0,3,frame,data);
        let p=&[0,0,1,0x41,1];let idr=&[0,0,1,0x65,1];
        send(8,0,idr);send(7,1,p);send(7,2,idr);
        for n in 3..=6 {send(7,n,p);}
        assert_eq!(VIDEO.load(Ordering::SeqCst),4);
        assert_eq!(report(RC_MEDIA_VIDEO_PRESENTED,1,3,2),RC_OK);
        assert_eq!(report(RC_MEDIA_VIDEO_PRESENTED,1,3,2),RC_ERR_REJECTED);
        send(7,7,p);send(7,8,idr);
        assert_eq!(VIDEO.load(Ordering::SeqCst),5);
        assert_eq!(report(RC_MEDIA_VIDEO_OPEN,2,0,0),RC_OK);
        assert_eq!(report(RC_MEDIA_VIDEO_DISCARDED,1,3,8),RC_ERR_REJECTED);
        assert_eq!(report(RC_MEDIA_AUDIO_OPEN,3,1000,2),RC_OK);
        for _ in 0..5 {cb.on_audio_pcm(7,1000,2,&[0;80]);}
        assert_eq!(AUDIO.load(Ordering::SeqCst),4);
        assert_eq!(report(RC_MEDIA_AUDIO_CONSUMED,3,20,0),RC_OK);
        cb.on_audio_pcm(7,1000,2,&[0;80]);
        assert_eq!(AUDIO.load(Ordering::SeqCst),5);
        assert_eq!(report(RC_MEDIA_AUDIO_DISCARDED,2,20,0),RC_ERR_REJECTED);
        assert_eq!(report(RC_MEDIA_AUDIO_DISCARDED,3,81,0),RC_ERR_INVALID_ARG);
        assert_eq!(report(RC_MEDIA_AUDIO_DISCARDED,3,20,0),RC_OK);
        cb.on_audio_pcm(7,1000,2,&[0;80]);
        assert_eq!(AUDIO.load(Ordering::SeqCst),6);
        cb.on_session_state(7,"disconnected","");
        send(7,9,idr);
        assert_eq!(VIDEO.load(Ordering::SeqCst),5);
    }

    #[test]
    fn pre_init_qr_host_alias_and_deny_unknown_fields() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _ = dispatch(r#"{"op":"shutdown"}"#);

        // Null pointer safety
        let null_ptr = unsafe { rc_dispatch_json(std::ptr::null()) };
        let null_resp: serde_json::Value =
            serde_json::from_str(unsafe { CStr::from_ptr(null_ptr) }.to_str().unwrap()).unwrap();
        unsafe { rc_string_free(null_ptr) };
        assert_eq!(null_resp["ok"], false);

        // QR invite + IPv6 host:port + UTF-8 alias cap
        let qr = dispatch(r#"{"op":"parse_qr","raw":"  rc123456789ABCDEFGHJKLMNPQ  "}"#);
        assert_eq!(qr["ok"], true);
        assert_eq!(qr["kind"], "invite");
        assert_eq!(qr["code"], "rc123456789ABCDEFGHJKLMNPQ");

        let hp = dispatch(r#"{"op":"parse_host_port","input":"[2001:db8::1]:11010"}"#);
        assert_eq!(hp["ok"], true);
        assert_eq!(hp["host"], "2001:db8::1");
        assert_eq!(hp["port"], 11010);

        let long_alias = "汉".repeat(70);
        let al = dispatch(&json!({"op":"normalize_alias","alias": long_alias}).to_string());
        assert_eq!(al["ok"], true);
        assert_eq!(al["alias"].as_str().unwrap().chars().count(), 64);

        // Extra unknown field rejected by deny_unknown_fields (falls through to not initialized)
        let bad = dispatch(r#"{"op":"parse_qr","raw":"rc123456789ABCDEFGHJKLMNPQ","extra":1}"#);
        assert_eq!(bad["ok"], false);

        // Pre-init decode_room and network plumbing
        let room_code = "rcet1:eyJuIjoiYSIsInMiOiJiIiwicCI6WyJ0Y3A6Ly94OjEiXX0";
        let room = dispatch(&json!({"op":"decode_room","code": room_code}).to_string());
        assert_eq!(room["ok"], true);
        assert_eq!(room["room"]["name"], "a");
        assert_eq!(room["room"]["secret"], "b");
        let run = |q: serde_json::Value| dispatch(&q.to_string());
        let presets = run(json!({"op":"public_peers"}));
        assert!(presets["peers"].as_array().unwrap().iter().all(|p| p["id"].is_string() && p["uri"].is_string()
            && p["label_en"].is_string() && p["label_zh"].is_string()));
        let urls: Vec<_> = presets["peers"].as_array().unwrap().iter().map(|p| p["uri"].clone()).collect();
        assert_eq!(run(json!({"op":"parse_room_peers","peers":urls}))["peers"].as_array().unwrap().len(), 4);
        let pin = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
        let peer = format!("ws://HOST/#pubkey={pin}");
        let peers = run(json!({"op":"parse_room_peers","peers":[&peer,&peer]}));
        assert_eq!(peers["peers"], json!([{"uri":"ws://host:80","public_key":pin}]));
        let mut spec = json!({"name":" lab ","secret":" synthetic ","peers":peers["peers"],"secure_mode":true});
        let normalized = run(json!({"op":"normalize_room","room":spec}))["room"].clone();
        assert_eq!(normalized["name"], "lab");
        assert_eq!(normalized["secret"], " synthetic ");
        let encoded = run(json!({"op":"encode_room","room":spec}));
        assert_eq!(run(json!({"op":"decode_room","code":encoded["code"]}))["room"], normalized);
        assert_eq!(run(json!({"op":"decode_room","code":spec.to_string()}))["room"], normalized);
        spec["secret"] = "x".repeat(600).into();
        assert_eq!(run(json!({"op":"decode_room","code":spec.to_string()}))["room"]["secret"], spec["secret"]);
        assert_eq!(run(json!({"op":"encode_room","room":spec}))["field"], "code");
        for (field, value) in [("name",json!(" ")), ("secret",json!("")), ("peers",json!([]))] {
            let mut invalid = normalized.clone();
            invalid[field] = value;
            assert_eq!(run(json!({"op":"normalize_room","room":invalid}))["field"],field);
        }
        assert_eq!(run(json!({"op":"parse_room_peers","peers":["not-a-url"]}))["field"], "peers.uri");
        assert_eq!(run(json!({"op":"parse_room_peers","peers":["ws://x#pubkey=bad"]}))["field"],"peers.public_key");
        let insecure_pin = json!({"name":"lab","secret":"synthetic","secure_mode":false,
            "peers":[{"uri":"ws://x:80","public_key":pin}]});
        assert_eq!(run(json!({"op":"normalize_room","room":insecure_pin}))["field"], "secure_mode");
        let bad_room = dispatch(r#"{"op":"decode_room","code":"bad"}"#);
        assert_eq!(bad_room["ok"], false);
        let extra_room = dispatch(&json!({"op":"decode_room","code": room_code,"extra":1}).to_string());
        assert_eq!(extra_room["ok"], false);

        assert_eq!(dispatch(r#"{"op":"set_broadcasts","csv":"192.168.1.255"}"#)["ok"], true);
        for req in [r#"{"op":"set_local_subnets","csv":"192.168.1.10/24"}"#,
                    r#"{"op":"set_dns_servers","csv":"127.0.0.53,127.0.0.54"}"#] {
            assert_eq!(dispatch(req), json!({"ok":true,"changed":true}));
            assert_eq!(dispatch(req), json!({"ok":true,"changed":false}));
        }
        assert_eq!(dispatch(r#"{"op":"set_local_subnets","csv":""}"#)["changed"], true);
        assert_eq!(dispatch(r#"{"op":"set_dns_servers","csv":""}"#)["changed"], true);
    }

    #[test]
    fn init_lifecycle_callbacks_token_isolation_and_clipboard() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _ = dispatch(r#"{"op":"shutdown"}"#);

        // Reject invalid/null config or unknown field
        assert_eq!(unsafe { rc_init(std::ptr::null(), RcCallbacksV2::default()) }, RC_ERR_INVALID_ARG);
        let bad_cfg = CString::new(r#"{"platform":"android","files_dir":"/tmp","device_name":"x","unknown":1}"#).unwrap();
        assert_eq!(unsafe { rc_init(bad_cfg.as_ptr(), RcCallbacksV2::default()) }, RC_ERR_INVALID_ARG);

        // Reject hot paths before init (and allow token == 0 for RC_MEDIA_HEVC_SUPPORT)
        assert_eq!(rc_feed_key(1, 0x1E, 1), RC_ERR_NOT_INIT);
        assert_eq!(unsafe { rc_send_clipboard(1, 1, b"a".as_ptr(), 1, 0) }, RC_ERR_NOT_INIT);
        assert_eq!(rc_report_media(0, RC_MEDIA_HEVC_SUPPORT, 1, 0, 0), RC_ERR_NOT_INIT);
        assert_eq!(rc_report_media(0, RC_MEDIA_KEYFRAME_REQUEST, 0, 0, 0), RC_ERR_STALE_TOKEN);
        assert_eq!(rc_report_media(0, RC_MEDIA_FALLBACK_H264, 0, 0, 0), RC_ERR_STALE_TOKEN);

        static PATCH_COUNT: AtomicUsize = AtomicUsize::new(0);
        static BIN_COUNT: AtomicUsize = AtomicUsize::new(0);
        static CURSOR_COUNT: AtomicUsize = AtomicUsize::new(0);
        PATCH_COUNT.store(0, Ordering::SeqCst);
        BIN_COUNT.store(0, Ordering::SeqCst);
        CURSOR_COUNT.store(0, Ordering::SeqCst);

        extern "C" fn on_patch(_ctx: *mut c_void, _domain: u32, ptr: *const c_char, len: usize) {
            if !ptr.is_null() && len > 0 {
                PATCH_COUNT.fetch_add(1, Ordering::SeqCst);
            }
        }
        extern "C" fn on_bin(
            _ctx: *mut c_void,
            _token: u64,
            _kind: u32,
            meta: *const c_char,
            ptr: *const u8,
            len: usize,
        ) {
            if !meta.is_null() && !ptr.is_null() && len > 0 {
                BIN_COUNT.fetch_add(1, Ordering::SeqCst);
            }
        }
        extern "C" fn on_cursor(_ctx: *mut c_void, _token: u64, _x: f32, _y: f32, _v: u8) {
            CURSOR_COUNT.fetch_add(1, Ordering::SeqCst);
        }

        let dir = temp_dir("lifecycle");
        let cfg = CString::new(
            json!({
                "platform": "android",
                "files_dir": dir.to_string_lossy(),
                "device_name": "TestPhone",
                "lang": "en",
                "audio_allowed": false
            })
            .to_string(),
        )
        .unwrap();
        let cbs = RcCallbacksV2 {
            ctx: std::ptr::null_mut(),
            on_state_patch: Some(on_patch),
            on_binary: Some(on_bin),
            on_cursor_pos: Some(on_cursor),
            on_video_frame: None,
            on_audio_pcm: None,
        };
        assert_eq!(unsafe { rc_init(cfg.as_ptr(), cbs) }, RC_OK);
        assert!(PATCH_COUNT.load(Ordering::SeqCst) >= 1);

        // Stale / zero token rejected on hot paths (including non-zero token with no active session)
        assert_eq!(rc_feed_key(0, 0x1E, 1), RC_ERR_STALE_TOKEN);
        assert_eq!(rc_feed_key(1, 0x1E, 1), RC_ERR_STALE_TOKEN);
        assert_eq!(rc_feed_stylus(1, 1, 100, 200, 512, 0, 0, 0, 0), RC_ERR_STALE_TOKEN);
        for kind in [
            RC_MOUSE_MOVE,
            RC_MOUSE_BUTTON_DOWN,
            RC_MOUSE_BUTTON_UP,
            RC_MOUSE_WHEEL_V,
            RC_MOUSE_WHEEL_H,
            RC_MOUSE_DELTA,
        ] {
            assert_eq!(rc_feed_mouse(0, kind, 0, 0, 0, 0, 0, 0), RC_ERR_STALE_TOKEN);
            assert_eq!(rc_feed_mouse(1, kind, 10, 20, 1, 5, -5, 0), RC_ERR_STALE_TOKEN);
        }
        assert_eq!(unsafe { rc_feed_text(1, b"hi".as_ptr(), 2) }, RC_ERR_STALE_TOKEN);
        assert_eq!(
            unsafe { rc_ime_event(1, RC_IME_COMMIT_TEXT, b"hi".as_ptr(), 2) },
            RC_ERR_STALE_TOKEN
        );
        assert_eq!(rc_report_media(1, RC_MEDIA_KEYFRAME_REQUEST, 0, 0, 0), RC_ERR_STALE_TOKEN);
        assert_eq!(rc_report_media(1, RC_MEDIA_FALLBACK_H264, 0, 0, 0), RC_ERR_STALE_TOKEN);
        assert_eq!(rc_report_media(0, RC_MEDIA_HEVC_SUPPORT, 1, 0, 0), RC_OK);
        assert_eq!(rc_report_media(0, 99, 0, 0, 0), RC_ERR_INVALID_ARG);
        assert_eq!(rc_feed_gamepad(1, 9, 0, 0, 0, 0, 0, 0, 0, 0), RC_ERR_INVALID_ARG);

        // A delayed tick must not replace the caller's last frame on failure.
        let prior = RcFrameEffects { viewport_scale: 3., viewport_pan_x: 8., viewport_pan_y: -5.,
            haptics_cue: 2, wants_vsync: 1, _pad: [4, 5], next_deadline_ms: 1024 };
        let mut effects = prior;
        for token in [0, 1] {
            assert_eq!(unsafe { rc_tick_frame(token, 1000, &mut effects) }, RC_ERR_STALE_TOKEN);
            assert_eq!(effects, prior);
        }
        assert_eq!(unsafe { rc_tick_frame(1, 1000, std::ptr::null_mut()) }, RC_ERR_INVALID_ARG);

        // Clipboard send without active session returns RC_ERR_REJECTED and does not crash
        assert_eq!(unsafe { rc_send_clipboard(1, 1, b"hello".as_ptr(), 5, 0) }, RC_ERR_REJECTED);
        assert_eq!(unsafe { rc_send_clipboard(1, 1, std::ptr::null(), 5, 0) }, RC_ERR_INVALID_ARG);

        // RPC deny_unknown_fields works post-init
        let bad_rpc = dispatch(r#"{"op":"set_clipboard_sync","enabled":true,"extra":1}"#);
        assert_eq!(bad_rpc["ok"], false);
        let good_rpc = dispatch(r#"{"op":"set_clipboard_sync","enabled":true}"#);
        assert_eq!(good_rpc["ok"], true);
        let bounds=json!({"top":0,"bottom":800,"left":0,"right":400});
        let keyboard=json!({"top":500,"bottom":800,"left":0,"right":400});
        assert_eq!(dispatch(&json!({"op":"bottom_occlusion","keyboard":keyboard,"bounds":bounds}).to_string())["bottom"],300.);
        assert_eq!(dispatch(r#"{"op":"ime_lift","focus":{"x":100,"y":700},"height":800,"top":0,"bottom":300,"margin":10,"bar":null}"#)["lift"],-210.);
        assert_eq!(rc_feed_gyro(1,0.,-1.,0.,0.01,0),RC_ERR_STALE_TOKEN);
        assert_eq!(rc_report_media(1,RC_MEDIA_VIDEO_OPEN,1,0,0),RC_ERR_STALE_TOKEN);
        let local=RcTouchContact{id:0,phase:0x81,x:100,y:100};
        assert_eq!(unsafe{rc_feed_touch(1,&local,1,20)},RC_ERR_STALE_TOKEN);

        // Verify FfiCallback binary + cursor paths directly
        let cb_arc = STATE.lock().unwrap().as_ref().unwrap().callback.clone();
        cb_arc.on_cursor_pos(1, true, 32768, 16384);
        cb_arc.on_clipboard(0, 1, b"remote-text");
        assert_eq!(CURSOR_COUNT.load(Ordering::SeqCst), 1);
        assert_eq!(BIN_COUNT.load(Ordering::SeqCst), 1);
        let mut png=[0;33];
        png[..16].copy_from_slice(b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR");
        cb_arc.on_app_icon(1,"app",&png);
        assert_eq!(BIN_COUNT.load(Ordering::SeqCst),1);
        png[19]=64;png[23]=64;
        cb_arc.on_app_icon(1,"app",&png);
        assert_eq!(BIN_COUNT.load(Ordering::SeqCst),2);

        // Clean shutdown
        let shut = dispatch(r#"{"op":"shutdown"}"#);
        assert_eq!(shut["ok"], true);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reentrant_dispatch_from_on_state_patch_does_not_deadlock() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _ = dispatch(r#"{"op":"shutdown"}"#);

        static REENTRY_OK: AtomicUsize = AtomicUsize::new(0);
        REENTRY_OK.store(0, Ordering::SeqCst);

        extern "C" fn reentrant_on_patch(
            _ctx: *mut c_void,
            _domain: u32,
            _ptr: *const c_char,
            _len: usize,
        ) {
            // Re-entering rc_dispatch_json during init and re-init must not deadlock on STATE.
            let resp = dispatch(r#"{"op":"set_clipboard_sync","enabled":true}"#);
            if resp["ok"] == true {
                REENTRY_OK.fetch_add(1, Ordering::SeqCst);
            }
        }

        let dir = temp_dir("reentrant");
        let cfg = CString::new(
            json!({
                "platform": "ios",
                "files_dir": dir.to_string_lossy(),
                "device_name": "ReentrantPhone",
                "lang": "en",
                "audio_allowed": false
            })
            .to_string(),
        )
        .unwrap();
        let cbs = RcCallbacksV2 {
            on_state_patch: Some(reentrant_on_patch),
            ..RcCallbacksV2::default()
        };

        // First init emits initial devices with STATE unlocked.
        assert_eq!(unsafe { rc_init(cfg.as_ptr(), cbs) }, RC_OK);
        let after_first = REENTRY_OK.load(Ordering::SeqCst);
        assert!(after_first >= 1, "expected reentrant dispatch during first rc_init");

        // Re-init calls callback_replaced() with STATE unlocked.
        assert_eq!(unsafe { rc_init(cfg.as_ptr(), cbs) }, RC_OK);
        let after_second = REENTRY_OK.load(Ordering::SeqCst);
        assert!(
            after_second > after_first,
            "expected reentrant dispatch during rc_init callback_replaced"
        );

        let _ = dispatch(r#"{"op":"shutdown"}"#);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
