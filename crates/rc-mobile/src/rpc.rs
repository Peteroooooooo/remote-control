//! Low-frequency commands from the local mobile UI. Session changes still go
//! through the token-scoped Engine methods; results arrive on the usual callbacks.

use std::net::{IpAddr, Ipv4Addr};

use crate::{
    doctor::{AndroidNetInfo, MobilePlatform},
    easytier_plugin,
    engine::{Engine, files::Operation},
    net_util,
    input::keyboard::{ImePoint, ImeRect, bottom_occlusion, ime_lift},
};
use serde::Deserialize;
use serde_json::json;


/// The file manager already serialized the full snapshots; borrow only the fields used to order rows.
pub fn file_view_rows(snapshot: &str) -> Vec<crate::state::file_view::JobRow> {
    #[derive(Deserialize)]
    struct Row { job_id: String, updated_at_ms: u64, phase: rc_files::Phase, can_retry: bool, can_cancel: bool }
    serde_json::from_str::<Vec<Row>>(snapshot).expect("file manager snapshot").into_iter().map(|r|
        crate::state::file_view::JobRow { id: r.job_id, updated_at_ms: r.updated_at_ms, phase: r.phase, can_retry: r.can_retry, can_cancel: r.can_cancel }
    ).collect()
}

use crate::state::onboarding::{self, Decision, Guide};
use crate::store::{MobilePrefs, NativePrefSource, ScreenOrientation, StreamOverrides, TouchMode};
use iroh::EndpointId;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrefSource { Android, Ios, Harmonyos }

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GuideId { HubFling, FullscreenTouch, MorphKeyboard, VirtualGamepad }

impl GuideId {
    fn slot(self, p: &mut MobilePrefs) -> (Guide, &mut bool) {
        let o = &mut p.onboarding;
        match self {
            Self::HubFling => (Guide::HubFling, &mut o.seen_hub_fling_v2),
            Self::FullscreenTouch => (Guide::FullscreenTouch, &mut o.seen_fs_touch_v2),
            Self::MorphKeyboard => (Guide::MorphKeyboard, &mut o.seen_morph_kb_v2),
            Self::VirtualGamepad => (Guide::VirtualGamepad, &mut o.seen_gamepad_v2),
        }
    }
}

/// Only these native scalar values can cross the migration boundary; no arbitrary strings or nested records.
#[derive(Deserialize, serde::Serialize)]
#[serde(untagged)]
pub enum NativeScalar { Flag(bool), Number(i64), Touch(TouchMode), Orientation(ScreenOrientation) }

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GlobalPref {
    TouchMode(TouchMode), FullscreenOrientation(ScreenOrientation), NativeMultiTouch(bool),
    EasytierIpv6(bool), ClipboardSyncEnabled(bool), ShowStatsHud(bool), ScrollSpeedPct(u16), TrackpadSensitivityPct(u16),
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum PrefsCommand {
    GetMobilePrefs {},
    MigrateMobilePrefs { source: PrefSource, peers: Vec<EndpointId>, values: BTreeMap<String, BTreeMap<String, NativeScalar>> },
    SetMobilePref { setting: GlobalPref },
    SetMobileStream {
        #[serde(deserialize_with = "Deserialize::deserialize")] peer: Option<EndpointId>,
        #[serde(deserialize_with = "Deserialize::deserialize")] overrides: Option<StreamOverrides>,
    },
    GetMobileStream { peer: Option<EndpointId> },
    ClearMobilePrefs {},
    GuideDecision { guide: GuideId, legacy_settings: bool },
    GuideSeen { guide: GuideId },
    GuideReplay {},
}

impl PrefsCommand {
    /// Returns the reply and, only after a successful mutation, a snapshot to publish outside the store lock.
    pub fn run(self, engine: &Engine) -> anyhow::Result<(Value, Option<Value>)> {
        use PrefsCommand::*;
        let mut store = engine.prefs_store();
        let before = store.data.mobile_prefs.clone();
        let mut p = before.clone().unwrap_or_default();
        let mut detail = json!({"ok":true});
        let import = matches!(&self, MigrateMobilePrefs{..});
        match self {
            GetMobilePrefs {} => return Ok((json!({"ok":true,"migrated":before.is_some(),"prefs":p}), None)),
            GetMobileStream { peer } => return Ok((json!({"ok":true,"stream":p.stream(peer.as_ref())}), None)),
            MigrateMobilePrefs { source, peers, values } => {
                let source = match source { PrefSource::Android => NativePrefSource::Android, PrefSource::Ios => NativePrefSource::Ios, PrefSource::Harmonyos => NativePrefSource::Harmony };
                store.import_mobile_prefs(|| Ok(MobilePrefs::from_native(source, &peers, |ns,key|
                    values.get(ns)?.get(key).map(|v| json!(v)))))?;
            }
            ClearMobilePrefs {} => p = MobilePrefs::default(),
            _ if before.is_none() => anyhow::bail!("migrate native preferences first"),
            SetMobilePref { setting } => match setting {
                GlobalPref::TouchMode(v) => p.touch_mode = v,
                GlobalPref::FullscreenOrientation(v) => p.fullscreen_orientation = v,
                GlobalPref::EasytierIpv6(v) => p.easytier_ipv6 = v,
                GlobalPref::NativeMultiTouch(v) => p.native_multi_touch = v,
                GlobalPref::ClipboardSyncEnabled(v) => p.clipboard_sync_enabled = v,
                GlobalPref::ShowStatsHud(v) => p.show_stats_hud = v,
                GlobalPref::ScrollSpeedPct(v) => p.scroll_speed_pct = MobilePrefs::normalize_scroll_speed_pct(v),
                GlobalPref::TrackpadSensitivityPct(v) => p.trackpad_sensitivity_pct = MobilePrefs::normalize_trackpad_sensitivity_pct(v),
            },
            SetMobileStream { peer: Some(id), overrides } => match overrides {
                Some(v) => { p.device_streams.insert(id, v); }
                None => { p.device_streams.remove(&id); }
            },
            SetMobileStream { peer: None, overrides } => p.stream_defaults = overrides.unwrap_or_default(),
            GuideDecision { guide, legacy_settings } => {
                let force = p.onboarding.force_replay;
                let (guide, seen) = guide.slot(&mut p);
                let decision = onboarding::decide(guide, *seen, force, store.data.devices.len(), legacy_settings);
                detail["decision"] = json!(match decision {
                    Decision::Show => "show", Decision::AlreadySeen => "already_seen",
                    Decision::MarkSeen => { *seen = true; "mark_seen" }
                });
            }
            GuideSeen { guide } => *guide.slot(&mut p).1 = true,
            GuideReplay {} => p.onboarding = crate::store::OnboardingPrefs { force_replay: true, ..Default::default() },
        }
        if !import { store.save_mobile_prefs(p)?; }
        let patch = (before != store.data.mobile_prefs).then(|| {
            let saved = store.data.mobile_prefs.as_ref().expect("successful preference write");
            if before.as_ref().is_none_or(|p| p.easytier_ipv6) != saved.easytier_ipv6 {
                engine.room_pref_changed();
            }
            if before.as_ref().is_none_or(|p| p.clipboard_sync_enabled != saved.clipboard_sync_enabled) {
                engine.set_clipboard_sync_enabled(saved.clipboard_sync_enabled);
            }
            json!({"op":"mobile_prefs","migrated":true,"prefs":saved})
        });
        Ok((detail, patch))
    }
}

/// Stateless, also accepted by rc_dispatch_json before the engine exists.
#[derive(Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum RoomCommand {
    DecodeRoom { code: String },
    NormalizeRoom { room: rc_net::easytier_room::RoomSpec },
    EncodeRoom { room: rc_net::easytier_room::RoomSpec },
    ParseRoomPeers { peers: Vec<String> },
    PublicPeers {},
}

impl RoomCommand {
    pub fn run(self) -> Value {
        use rc_net::easytier_room::{PUBLIC_PEERS, RoomError, encode_code, parse_peers};
        let result = match &self {
            Self::DecodeRoom { code } => easytier_plugin::decode_room(code).map(|r| json!({"ok":true,"room":r})),
            Self::NormalizeRoom { room } => room.normalized().map(|r| json!({"ok":true,"room":r})),
            Self::EncodeRoom { room } => encode_code(room).map(|c| json!({"ok":true,"code":c})),
            Self::ParseRoomPeers { peers } => parse_peers(peers.iter().map(String::as_str)).map(|p| json!({"ok":true,"peers":p})),
            Self::PublicPeers {} => return json!({"ok":true,"peers":PUBLIC_PEERS.iter().map(|p|
                json!({"id":p.id,"uri":p.uri,"label_zh":p.label_zh,"label_en":p.label_en})
            ).collect::<Vec<_>>()}),
        };
        result.unwrap_or_else(|err| {
            let field = match err {
                RoomError::IncompleteRoom => match self {
                    Self::NormalizeRoom { room } | Self::EncodeRoom { room } if room.name.trim().is_empty() => "name",
                    Self::NormalizeRoom { room } | Self::EncodeRoom { room } if room.secret.is_empty() => "secret",
                    Self::NormalizeRoom { .. } | Self::EncodeRoom { .. } => "peers",
                    _ => "room",
                },
                RoomError::PublicPeerCannotRelay => "relay_peer",
                RoomError::InvalidPeer => "peers.uri",
                RoomError::InvalidPublicKey | RoomError::ConflictingPublicKey => "peers.public_key",
                RoomError::PinRequiresSecureMode => "secure_mode",
                RoomError::InvalidCode | RoomError::CodeTooLong => "code",
            };
            json!({"ok":false,"field":field,"error":err.to_string()})
        })
    }
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Command {
    // A struct variant, even with no fields, rejects extra keys.
    BottomOcclusion { keyboard: ImeRect, bounds: ImeRect },
    ImeLift { focus: ImePoint, height: f32, top: f32, bottom: f32, margin: f32, bar: Option<ImeRect> },
    ListDevices {},
    ForgetDevice {
        id: String,
    },
    RenameDevice {
        id: String,
        alias: String,
    },
    RespondRemember {
        id: String,
        accept: bool,
    },
    FocusWindowForPreview {
        token: u64,
        hwnd: u64,
    },
    FinishLivePreviewFocus {
        token: u64,
    },
    SetRememberMonitorDpi {
        id: String,
        token: u64,
        enabled: bool,
    },
    SetAutoPrivacy {
        id: String,
        token: u64,
        on: bool,
    },
    RememberDevice {
        id: String,
    },
    CancelRemember {
        id: String,
    },
    RetryDevice {
        id: String,
    },
    SetDeviceName {
        name: String,
    },
    SetLanguage {
        lang: String,
    },
    SetPublicRelays { enabled: bool },
    SetOwnRelayEnabled { url: String, enabled: bool },
    UndoRemoveOwnRelay { url: String },
    ClaimOwnRelay { code: String },
    ProbeOwnRelays { #[serde(skip_serializing_if = "Option::is_none")] watch: Option<bool> },
    SetPrimaryRelay {
        url: String,
    },
    RemoveOwnRelay {
        url: String,
    },
    SetLockOnDisconnect {
        id: String,
        token: u64,
        on: bool,
    },
    SendLockOnDisconnect {
        id: String,
        token: u64,
        on: bool,
    },
    SetClipboardSync {
        enabled: bool,
    },
    ClipboardApplied {
        token: u64,
        fingerprint: u64,
    },
    SetBroadcasts {
        csv: String,
    },
    SetLocalSubnets {
        csv: String,
    },
    SetDnsServers {
        csv: String,
    },
    SetSelfForm {
        form: u8,
    },
    TriggerScan {},
    NetworkChanged {},
    OnForeground {},
    OnBackground {},
    SetEasytier {
        code: String,
    },
    PasteCode {
        text: String,
    },
    DiagnoseNetwork {
        net_info_json: String,
        platform: String,
    },
    Connect {
        id: String,
        fit_w: u16,
        fit_h: u16,
        fps: u8,
        relay_only: bool,
        #[serde(default)]
        relay_tcp: bool,
        screen_w: u16,
        screen_h: u16,
        screen_hz: u16,
        watch_windows: u8,
        token: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        display_override: Option<String>,
    },
    ConfirmInitialDisplay {
        token: u64,
    },
    SetRelayOnly {
        relay_only: bool,
    },
    SetRelayTcp {
        relay_tcp: bool,
    },
    SetWatchWindows {
        mode: u8,
    },
    SetQuality {
        fit_w: u16,
        fit_h: u16,
        short_side: u16,
        fps: u8,
        kbps: u32,
        yuv444: bool,
        auto_fps: bool,
    },
    SelectMonitor {
        index: u8,
    },
    SetMonitorDpi {
        id: String,
        dpi: u16,
    },
    FocusWindow {
        hwnd: u64,
    },
    MoveWindowToMonitor {
        hwnd: u64,
        monitor: u8,
    },
    CreateVirtualDisplay {
        id: String,
        follow_controller: bool,
        width: u16,
        height: u16,
        hz: u16,
        mark_has_auto: bool,
        is_auto_kind: bool,
    },
    CloseVirtualDisplay {
        id: String,
    },
    /// The size is this screen's, for the display that is created when there is none.
    SetVirtualMain {
        on: bool,
        width: u16,
        height: u16,
        hz: u16,
    },
    InstallVirtualDisplayDriver {},
    InstallGamepadDriver {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        token: Option<u64>,
    },
    SetPrivacyScreen {
        on: bool,
    },
    SetPrivacyOverlay {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        token: Option<u64>,
        overlay: bool,
    },
    RetryPrivacyWithOverlay {
        id: String,
    },
    SendUnlock {
        secret: String,
        is_pin: bool,
        auto: bool,
    },
    ReleaseAll {},
    SetAudioEnabled {
        enabled: bool,
    },
    SetAudioDeviceRate {
        rate_hz: i32,
    },
    ToggleAudioEnabled {},
    SetAudioVolume {
        volume: i32,
        commit: bool,
    },
    SetHostAudioVolume {
        volume: i32,
        commit: bool,
    },
    ToggleHostAudioMute {},
    SetAudioOptions {
        lossless: bool,
        channels: i32,
    },
    OpenFileTransferDir {},
    RetainedFileUploads {},
    SendFiles {
        payload: String,
    },
    SendFileText {
        payload: String,
    },
    CancelFileTransfer {
        payload: String,
    },
    RetryFileTransfer {
        payload: String,
    },
    #[serde(untagged)]
    Room(RoomCommand),
}

fn parse_platform(platform: &str) -> MobilePlatform<'_> {
    let trimmed = platform.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("android") {
        MobilePlatform::Android
    } else if trimmed.eq_ignore_ascii_case("ios") {
        MobilePlatform::Ios("iOS")
    } else if trimmed.eq_ignore_ascii_case("ipados") {
        MobilePlatform::Ios("iPadOS")
    } else if trimmed.eq_ignore_ascii_case("harmonyos") {
        MobilePlatform::HarmonyOs("HarmonyOS")
    } else {
        MobilePlatform::HarmonyOs(trimmed)
    }
}

fn ok_or_error(res: anyhow::Result<()>) -> String {
    match res {
        Ok(()) => r#"{"ok":true}"#.into(),
        Err(e) => json!({"ok": false, "error": format!("{e:#}")}).to_string(),
    }
}

/// `ok` acknowledges dispatch only, not a remote result, except for commands
/// that return structured payloads (`paste_code`, `decode_room`, `diagnose_network`,
/// `confirm_initial_display`, `retry_privacy_with_overlay`) or synchronous errors.
pub fn dispatch_json(engine: &Engine, req_json: &str) -> String {
    let command: Command = match serde_json::from_str(req_json) {
        Ok(command) => command,
        Err(e) => return json!({"ok": false, "error": e.to_string()}).to_string(),
    };
    match command {
        Command::BottomOcclusion { keyboard, bounds } => return json!({"ok":true,"bottom":bottom_occlusion(keyboard,bounds)}).to_string(),
        Command::ImeLift { focus, height, top, bottom, margin, bar } => return json!({"ok":true,"lift":ime_lift(focus,height,top,bottom,margin,bar)}).to_string(),
        Command::ListDevices {} => engine.refresh_devices(),
        Command::ForgetDevice { id } => engine.forget_device(&id),
        Command::RenameDevice { id, alias } => engine.rename_device(&id, &alias),
        Command::RespondRemember { id, accept } => {
            if accept {
                engine.agree_remember(&id);
            } else {
                engine.refuse_remember(&id);
            }
        }
        Command::FocusWindowForPreview { token, hwnd } => {
            engine.focus_window_for_preview(token, hwnd)
        }
        Command::FinishLivePreviewFocus { token } => engine.finish_live_preview_focus(token),
        Command::SetRememberMonitorDpi { id, token, enabled } => {
            engine.set_remember_monitor_dpi(&id, token, enabled)
        }
        Command::SetAutoPrivacy { id, token, on } => {
            engine.set_session_auto_privacy(&id, token, on)
        }
        Command::RememberDevice { id } => engine.remember_device(&id),
        Command::CancelRemember { id } => engine.cancel_remember(&id),
        Command::RetryDevice { id } => engine.retry_device(&id),
        Command::SetDeviceName { name } => engine.set_device_name(&name),
        Command::SetLanguage { lang } => engine.set_language(&lang),
        Command::SetPublicRelays { enabled } => engine.set_public_relays(enabled),
        Command::SetOwnRelayEnabled { url, enabled } => return ok_or_error(engine.set_own_relay_enabled(url.trim(), enabled)),
        Command::UndoRemoveOwnRelay { url } => return ok_or_error(engine.undo_remove_own_relay(url.trim())),
        Command::ProbeOwnRelays { watch } => engine.probe_own_relays(watch),
        Command::ClaimOwnRelay { code } => return match engine.claim_own_relay(&code) {
            Ok((url, host)) => json!({"ok":true, "url":url, "host":host}).to_string(),
            Err(e) => json!({"ok":false, "error":format!("{e:#}")}).to_string(),
        },
        Command::SetPrimaryRelay { url } => return ok_or_error(engine.set_primary_relay(url.trim())),
        Command::RemoveOwnRelay { url } => return ok_or_error(engine.remove_own_relay(url.trim())),
        Command::SetLockOnDisconnect { id, token, on } => {
            engine.set_lock_on_disconnect(&id, token, on)
        }
        Command::SendLockOnDisconnect { id, token, on } => {
            engine.send_lock_on_disconnect(&id, token, on)
        }
        Command::SetClipboardSync { enabled } => engine.set_clipboard_sync_enabled(enabled),
        Command::ClipboardApplied { token, fingerprint } => {
            engine.record_remote_clipboard_applied_fp(token, fingerprint);
        }
        Command::SetBroadcasts { csv } => {
            let addrs: Vec<Ipv4Addr> = csv
                .split(|c: char| c == ',' || c.is_whitespace())
                .map(str::trim)
                .filter_map(|s| s.parse::<Ipv4Addr>().ok())
                .collect();
            engine.set_broadcast_addrs(addrs);
        }
        Command::SetLocalSubnets { csv } => {
            let changed = net_util::set_local_v4_subnets(&csv);
            return json!({"ok": true, "changed": changed}).to_string();
        }
        Command::SetDnsServers { csv } => {
            let ips: Vec<IpAddr> = csv
                .split(|c: char| c == ',' || c.is_whitespace())
                .map(str::trim)
                .filter_map(|s| s.parse::<IpAddr>().ok())
                .collect();
            let changed = net_util::set_ohos_dns_servers(ips);
            if changed {
                engine.network_changed();
            }
            return json!({"ok": true, "changed": changed}).to_string();
        }
        Command::SetSelfForm { form } => engine.set_self_form(form),
        Command::TriggerScan {} => engine.trigger_scan(),
        Command::NetworkChanged {} => engine.network_changed(),
        Command::OnForeground {} => engine.on_foreground(),
        Command::OnBackground {} => engine.on_background(),
        Command::Room(cmd) => return cmd.run().to_string(),
        Command::SetEasytier { code } => return ok_or_error(engine.set_easytier(&code)),
        Command::PasteCode { text } => {
            let res = engine.paste_code(&text);
            return serde_json::to_string(&res)
                .unwrap_or_else(|e| json!({"ok": false, "error": e.to_string()}).to_string());
        }
        Command::DiagnoseNetwork {
            net_info_json,
            platform,
        } => {
            let env: AndroidNetInfo = match serde_json::from_str(&net_info_json) {
                Ok(env) => env,
                Err(e) => return json!({"ok": false, "error": e.to_string()}).to_string(),
            };
            let report = engine.diagnose_network(env, parse_platform(&platform));
            return json!({"ok": true, "report": report}).to_string();
        }
        Command::Connect {
            id,
            fit_w,
            fit_h,
            fps,
            relay_only,
            relay_tcp,
            screen_w,
            screen_h,
            screen_hz,
            watch_windows,
            token,
            display_override,
        } => {
            return ok_or_error(engine.connect_with_initial_display(
                &id,
                fit_w,
                fit_h,
                fps,
                relay_only,
                relay_tcp,
                screen_w,
                screen_h,
                screen_hz,
                watch_windows,
                token,
                display_override,
            ));
        }
        Command::ConfirmInitialDisplay { token } => {
            let confirmed = engine.confirm_initial_display(token);
            return json!({"ok": true, "confirmed": confirmed}).to_string();
        }
        Command::SetRelayOnly { relay_only } => engine.set_relay_only(relay_only),
        Command::SetRelayTcp { relay_tcp } => engine.set_relay_tcp(relay_tcp),
        Command::SetWatchWindows { mode } => engine.set_watch_windows(mode),
        Command::SetQuality {
            fit_w,
            fit_h,
            short_side,
            fps,
            kbps,
            yuv444,
            auto_fps,
        } => engine.set_quality(fit_w, fit_h, short_side, fps, kbps, yuv444, auto_fps),
        Command::SelectMonitor { index } => engine.select_monitor(index),
        Command::SetMonitorDpi { id, dpi } => engine.set_monitor_dpi(id, dpi),
        Command::FocusWindow { hwnd } => engine.focus_window(hwnd),
        Command::MoveWindowToMonitor { hwnd, monitor } => {
            engine.move_window_to_monitor(hwnd, monitor)
        }
        Command::CreateVirtualDisplay {
            id,
            follow_controller,
            width,
            height,
            hz,
            mark_has_auto,
            is_auto_kind,
        } => engine.create_virtual_display(
            &id,
            follow_controller,
            width,
            height,
            hz,
            mark_has_auto,
            is_auto_kind,
        ),
        Command::CloseVirtualDisplay { id } => engine.close_virtual_display(&id),
        Command::SetVirtualMain { on, width, height, hz } => engine.set_virtual_main(on, width, height, hz),
        Command::InstallVirtualDisplayDriver {} => engine.install_virtual_display_driver(),
        Command::InstallGamepadDriver { token } => match token {
            Some(t) if t != 0 => engine.install_session_gamepad_driver(t),
            _ => engine.install_gamepad_driver(),
        },
        Command::SetPrivacyScreen { on } => engine.set_privacy_screen(on),
        Command::SetPrivacyOverlay { id, token, overlay } => match token {
            Some(t) => engine.set_session_privacy_overlay(&id, t, overlay),
            None => engine.set_privacy_overlay(&id, overlay),
        },
        Command::RetryPrivacyWithOverlay { id } => {
            let retried = engine.retry_privacy_with_overlay(&id);
            return json!({"ok": true, "retried": retried}).to_string();
        }
        Command::SendUnlock {
            secret,
            is_pin,
            auto,
        } => engine.send_unlock(secret, is_pin, auto),
        Command::ReleaseAll {} => engine.send_release_all(),
        Command::SetAudioEnabled { enabled } => engine.set_audio_allowed(enabled),
        Command::SetAudioDeviceRate { rate_hz } => engine.set_audio_device_rate(rate_hz),
        Command::ToggleAudioEnabled {} => engine.toggle_audio_enabled(),
        Command::SetAudioVolume { volume, commit } => engine.set_audio_volume(volume, commit),
        Command::SetHostAudioVolume { volume, commit } => {
            engine.set_host_audio_volume(volume, commit)
        }
        Command::ToggleHostAudioMute {} => engine.toggle_host_audio_mute(),
        Command::SetAudioOptions { lossless, channels } => {
            engine.set_audio_options(lossless, channels)
        }
        Command::OpenFileTransferDir {} => engine.open_file_transfer_dir(),
        Command::RetainedFileUploads {} => return json!({"ok":true,"ids":engine.retained_file_uploads()}).to_string(),
        Command::SendFiles { payload } => {
            return ok_or_error(engine.file_operation(Operation::SendFiles, &payload));
        }
        Command::SendFileText { payload } => {
            return ok_or_error(engine.file_operation(Operation::SendText, &payload));
        }
        Command::CancelFileTransfer { payload } => {
            return ok_or_error(engine.file_operation(Operation::CancelTransfer, &payload));
        }
        Command::RetryFileTransfer { payload } => {
            return ok_or_error(engine.file_operation(Operation::RetryTransfer, &payload));
        }
    }
    r#"{"ok":true}"#.into()
}

#[cfg(test)]
mod tests {
    use super::Command;
    use serde_json::{Value, json};

    #[test]
    fn every_command_round_trips_and_rejects_extra_fields() {
        let cases: &[(&[&str], Value)] = &[
            (&[], json!({"op":"list_devices"})),
            (&[], json!({"op":"retained_file_uploads"})),
            (&[], json!({"op":"forget_device","id":"a"})),
            (&[], json!({"op":"rename_device","id":"a","alias":"工作室 \"A\""})),
            (&[], json!({"op":"respond_remember","id":"a","accept":true})),
            (&[], json!({"op":"respond_remember","id":"a","accept":false})),
            (&[], json!({"op":"focus_window_for_preview","token":u64::MAX,"hwnd":u64::MAX})),
            (&[], json!({"op":"finish_live_preview_focus","token":7})),
            (&[], json!({"op":"set_remember_monitor_dpi","id":"a","token":7,"enabled":true})),
            (&[], json!({"op":"set_auto_privacy","id":"a","token":7,"on":false})),
            (&[], json!({"op":"remember_device","id":"a"})),
            (&[], json!({"op":"cancel_remember","id":"a"})),
            (&[], json!({"op":"retry_device","id":"a"})),
            (&[], json!({"op":"set_device_name","name":"客厅手机"})),
            (&[], json!({"op":"set_language","lang":"zh"})),
            (&[], json!({"op":"set_public_relays","enabled":false})),
            (&[], json!({"op":"set_own_relay_enabled","url":"https://r.test/","enabled":true})),
            (&[], json!({"op":"undo_remove_own_relay","url":"https://r.test/"})),
            (&[], json!({"op":"claim_own_relay","code":"rcr1..."})),
            (&["watch"], json!({"op":"probe_own_relays","watch":true})),
            (&[], json!({"op":"probe_own_relays"})),
            (&[], json!({"op":"set_primary_relay","url":""})),
            (&[], json!({"op":"remove_own_relay","url":"https://relay.example.com/"})),
            (&[], json!({"op":"set_lock_on_disconnect","id":"a","token":u64::MAX,"on":false})),
            (&[], json!({"op":"send_lock_on_disconnect","id":"a","token":7,"on":true})),
            (&[], json!({"op":"set_clipboard_sync","enabled":true})),
            (&[], json!({"op":"clipboard_applied","token":7,"fingerprint":42})),
            (&[], json!({"op":"set_broadcasts","csv":"192.168.1.255"})),
            (&[], json!({"op":"set_local_subnets","csv":"192.168.1.10/24"})),
            (&[], json!({"op":"set_dns_servers","csv":"1.1.1.1,8.8.8.8"})),
            (&[], json!({"op":"set_self_form","form":2})),
            (&[], json!({"op":"trigger_scan"})),
            (&[], json!({"op":"network_changed"})),
            (&[], json!({"op":"on_foreground"})),
            (&[], json!({"op":"on_background"})),
            (&[], json!({"op":"decode_room","code":"rcet1:abc"})),
            (&[], json!({"op":"public_peers"})),
            (&[], json!({"op":"parse_room_peers","peers":["ws://x"]})),
            (&[], json!({"op":"normalize_room","room":{"name":"a","secret":"b","peers":[],"secure_mode":false}})),
            (&[], json!({"op":"encode_room","room":{"name":"a","secret":"b","peers":[],"secure_mode":false}})),
            (&[], json!({"op":"set_easytier","code":""})),
            (&[], json!({"op":"paste_code","text":"rc1..."})),
            (&[], json!({"op":"diagnose_network","net_info_json":"{}","platform":"android"})),
            (
                &["display_override", "relay_tcp"],
                json!({
                    "op":"connect",
                    "id":"a",
                    "fit_w":1920,
                    "fit_h":1080,
                    "fps":60,
                    "relay_only":false,
                    "relay_tcp":true,
                    "screen_w":1920,
                    "screen_h":1080,
                    "screen_hz":60,
                    "watch_windows":1,
                    "token":7,
                    "display_override":"disp-1"
                }),
            ),
            (&[], json!({"op":"confirm_initial_display","token":7})),
            (&[], json!({"op":"set_relay_only","relay_only":true})),
            (&[], json!({"op":"set_relay_tcp","relay_tcp":true})),
            (&[], json!({"op":"set_watch_windows","mode":2})),
            (
                &[],
                json!({
                    "op":"set_quality",
                    "fit_w":1920,
                    "fit_h":1080,
                    "short_side":1080,
                    "fps":60,
                    "kbps":12000,
                    "yuv444":false,
                    "auto_fps":true
                }),
            ),
            (&[], json!({"op":"select_monitor","index":1})),
            (&[], json!({"op":"set_monitor_dpi","id":"m1","dpi":150})),
            (&[], json!({"op":"focus_window","hwnd":99})),
            (&[], json!({"op":"move_window_to_monitor","hwnd":99,"monitor":1})),
            (
                &[],
                json!({
                    "op":"create_virtual_display",
                    "id":"a",
                    "follow_controller":true,
                    "width":1920,
                    "height":1080,
                    "hz":60,
                    "mark_has_auto":true,
                    "is_auto_kind":true
                }),
            ),
            (&[], json!({"op":"close_virtual_display","id":"v1"})),
            (&[], json!({"op":"set_virtual_main","on":true,"width":3000,"height":2000,"hz":120})),
            (&[], json!({"op":"install_virtual_display_driver"})),
            (&["token"], json!({"op":"install_gamepad_driver","token":7})),
            (&[], json!({"op":"set_privacy_screen","on":true})),
            (&["token"], json!({"op":"set_privacy_overlay","id":"a","token":7,"overlay":true})),
            (&[], json!({"op":"retry_privacy_with_overlay","id":"a"})),
            (&[], json!({"op":"send_unlock","secret":"1234","is_pin":true,"auto":false})),
            (&[], json!({"op":"release_all"})),
            (&[], json!({"op":"set_audio_enabled","enabled":true})),
            (&[], json!({"op":"set_audio_device_rate","rate_hz":48000})),
            (&[], json!({"op":"toggle_audio_enabled"})),
            (&[], json!({"op":"set_audio_volume","volume":80,"commit":true})),
            (&[], json!({"op":"set_host_audio_volume","volume":50,"commit":false})),
            (&[], json!({"op":"toggle_host_audio_mute"})),
            (&[], json!({"op":"set_audio_options","lossless":true,"channels":2})),
            (&[], json!({"op":"open_file_transfer_dir"})),
            (&[], json!({"op":"send_files","payload":"{}"})),
            (&[], json!({"op":"send_file_text","payload":"{}"})),
            (&[], json!({"op":"cancel_file_transfer","payload":"{}"})),
            (&[], json!({"op":"retry_file_transfer","payload":"{}"})),
        ];

        for (optional, base) in cases {
            let mut request = base.clone();
            let command: Command = serde_json::from_str(&request.to_string()).unwrap();
            assert_eq!(serde_json::to_value(command).unwrap(), request);
            for field in request.as_object().unwrap().keys() {
                let mut missing = request.clone();
                missing.as_object_mut().unwrap().remove(field);
                if optional.contains(&field.as_str()) {
                    assert!(
                        serde_json::from_value::<Command>(missing).is_ok(),
                        "{request} without optional {field}"
                    );
                } else {
                    assert!(
                        serde_json::from_value::<Command>(missing).is_err(),
                        "{request} without {field}"
                    );
                }
            }
            request["extra"] = Value::Null;
            assert!(
                serde_json::from_str::<Command>(&request.to_string()).is_err(),
                "{request}"
            );
        }
    }

    #[test]
    fn rejects_unknown_commands_and_missing_or_mistyped_arguments() {
        for request in [
            r#"{"op":"close_window","hwnd":1}"#,
            r#"{"op":"respond_remember","id":"a"}"#,
            r#"{"op":"set_auto_privacy","id":"a","on":true}"#,
            r#"{"op":"focus_window_for_preview","token":-1,"hwnd":1}"#,
            r#"{"op":"respond_remember","id":"a","accept":"false"}"#,
            r#"{"op":"set_lock_on_disconnect","id":"a","token":"7","on":true}"#,
            r#"{"op":"set_primary_relay","url":null}"#,
            r#"{"op":"list_devices","op":"forget_device","id":"a"}"#,
            r#"{"op":"connect","id":"a","extra":1}"#,
        ] {
            assert!(
                serde_json::from_str::<Command>(request).is_err(),
                "{request}"
            );
        }
    }
}
