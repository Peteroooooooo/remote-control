//! Per-session audio state, host-volume feedback, and playback preferences.

use super::Engine;
use crate::{store::AudioPref, tunables::{HOST_VOL_ECHO, HOST_VOL_THROTTLE}};
use rc_audio::{SAMPLE_RATE, normalize_lossless_rate};
use rc_proto::proto::{AudioCfg, HOST_VOL_UNCHANGED, Msg};
use rc_viewer::session::AudioHook;
use serde::Serialize;
use std::{sync::Arc, time::Instant};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AudioStateJson {
    enabled: bool,
    volume: u8,
    last_nonzero_vol: u8,
    channels: u8,
    lossless: bool,
    active_rate_hz: u32,
    host_volume: u8,
    host_last_nonzero_vol: u8,
}

pub(super) struct AudioEngineState {
    session_token: u64,
    device_id: Option<String>,
    /// App-wide playback gate (always open on Android, opt-in on iOS).
    allowed: bool,
    enabled: bool,
    volume: u8,
    last_nonzero_vol: u8,
    channels: u8,
    lossless: bool,
    active_rate_hz: u32,
    device_max_rate_hz: u32,
    host_volume: u8,
    reported_host_vol: Option<u8>,
    reported_host_muted: Option<bool>,
    last_nonzero_host_vol: u8,
    host_vol_dragging: bool,
    last_host_vol_sent: Option<Instant>,
    last_host_vol_sent_val: Option<u8>,
    last_host_vol_cmd_at: Option<Instant>,
}

impl Default for AudioEngineState {
    fn default() -> Self {
        Self {
            session_token: 0,
            device_id: None,
            allowed: true,
            enabled: true,
            volume: 100,
            last_nonzero_vol: 100,
            channels: 2,
            lossless: false,
            active_rate_hz: SAMPLE_RATE,
            device_max_rate_hz: 0,
            host_volume: HOST_VOL_UNCHANGED,
            reported_host_vol: None,
            reported_host_muted: None,
            last_nonzero_host_vol: 100,
            host_vol_dragging: false,
            last_host_vol_sent: None,
            last_host_vol_sent_val: None,
            last_host_vol_cmd_at: None,
        }
    }
}

impl AudioEngineState {
    pub(super) fn new(allowed: bool) -> Self {
        Self { allowed, ..Self::default() }
    }

    pub(super) fn end_session(&mut self) {
        self.session_token = 0;
        self.device_id = None;
        self.host_vol_dragging = false;
    }

    fn display_host_volume(&self) -> u8 {
        if self.reported_host_muted == Some(true) {
            0
        } else if self.host_volume <= 100 {
            self.host_volume
        } else {
            self.reported_host_vol.unwrap_or(100).min(100)
        }
    }

    fn set_host_volume_target(&mut self, vol: u8) {
        self.reported_host_muted = None;
        self.host_volume = vol;
        if vol > 0 {
            self.last_nonzero_host_vol = vol;
        }
    }

    fn on_host_audio_state(&mut self, volume: u8, muted: bool) -> bool {
        if self.host_vol_dragging
            || self.last_host_vol_cmd_at.is_some_and(|t| t.elapsed() < HOST_VOL_ECHO)
        {
            return false;
        }
        let prev_display = self.display_host_volume();
        let prev_last_nz = self.last_nonzero_host_vol;
        let vol = volume.min(100);
        self.reported_host_vol = Some(vol);
        self.reported_host_muted = Some(muted);
        if vol > 0 {
            self.last_nonzero_host_vol = vol;
        }
        if !muted && self.host_volume <= 100 {
            self.host_volume = vol;
        }
        let changed = self.display_host_volume() != prev_display;
        if changed {
            self.last_host_vol_sent_val = None;
        }
        changed || self.last_nonzero_host_vol != prev_last_nz
    }

    fn is_host_muted(&self) -> bool {
        self.display_host_volume() == 0
    }

    fn to_pref(&self) -> crate::store::AudioPref {
        crate::store::AudioPref {
            enabled: self.enabled,
            volume: self.volume,
            channels: self.channels.clamp(1, 2),
            lossless: self.lossless,
            // Never persist host speaker volume across sessions; reconnecting must not
            // overwrite whatever volume the user currently has on the computer.
            host_volume: HOST_VOL_UNCHANGED,
            ..Default::default()
        }
    }

    fn playback_enabled(&self) -> bool {
        self.allowed && self.enabled
    }

    fn to_cfg(&self) -> AudioCfg {
        let host_volume = if self.reported_host_muted == Some(true) || self.host_volume > 100 {
            HOST_VOL_UNCHANGED
        } else {
            self.host_volume
        };
        AudioCfg {
            enabled: self.playback_enabled(),
            channels: self.channels.clamp(1, 2),
            lossless: self.lossless,
            max_rate_hz: self.device_max_rate_hz,
            host_volume,
        }
    }

    fn to_json(&self) -> AudioStateJson {
        AudioStateJson {
            enabled: self.enabled,
            volume: self.volume,
            last_nonzero_vol: self.last_nonzero_vol,
            channels: self.channels.clamp(1, 2),
            lossless: self.lossless,
            active_rate_hz: self.active_rate_hz,
            host_volume: self.display_host_volume(),
            host_last_nonzero_vol: self.last_nonzero_host_vol,
        }
    }
}

impl Engine {
    pub(super) fn start_session_audio(&self, session_token: u64, device_id: &str, initial_audio: &AudioPref) {
        let audio_json = {
            let mut a = self.inner.audio.lock().unwrap();
            a.session_token = session_token;
            a.device_id = Some(device_id.to_owned());
            a.enabled = initial_audio.enabled;
            a.volume = initial_audio.volume;
            a.last_nonzero_vol = initial_audio.volume;
            a.channels = initial_audio.channels;
            a.lossless = initial_audio.lossless;
            a.active_rate_hz = SAMPLE_RATE;
            a.host_volume = HOST_VOL_UNCHANGED;
            a.reported_host_vol = None;
            a.reported_host_muted = None;
            a.last_nonzero_host_vol = 100;
            a.host_vol_dragging = false;
            a.last_host_vol_sent = None;
            a.last_host_vol_sent_val = None;
            a.last_host_vol_cmd_at = None;
            self.inner.audio_runtime.set_enabled(a.playback_enabled());
            self.inner.audio_runtime.set_volume(a.volume);
            self.inner.audio_runtime.set_active_rate_hz(SAMPLE_RATE);
            self.inner
                .audio_runtime
                .set_away(self.inner.is_background());
            self.inner.audio_runtime.request_reset();
            serde_json::to_string(&a.to_json()).ok()
        };
        if let Some(json) = audio_json {
            self.inner.cb.on_audio_state(session_token, &json);
        }
    }

    pub(super) fn session_audio_hook(&self, session_token: u64) -> AudioHook {
        let inner_audio_cfg = self.inner.clone();
        let inner_audio_rate = self.inner.clone();
        let inner_host_audio = self.inner.clone();
        AudioHook {
            sink: crate::create_audio_sink(),
            build_cfg: Arc::new(move || inner_audio_cfg.audio.lock().unwrap().to_cfg()),
            runtime: self.inner.audio_runtime.clone(),
            on_active_rate: Arc::new(move |rate_hz| {
                let json = {
                    let mut a = inner_audio_rate.audio.lock().unwrap();
                    if a.session_token != session_token || a.device_id.is_none() {
                        return;
                    }
                    let clamped = rate_hz.clamp(44_100, 192_000);
                    if a.active_rate_hz == clamped {
                        None
                    } else {
                        a.active_rate_hz = clamped;
                        serde_json::to_string(&a.to_json()).ok()
                    }
                };
                if let Some(json) = json {
                    inner_audio_rate.cb.on_audio_state(session_token, &json);
                }
            }),
            on_host_audio_state: Arc::new(move |volume, muted| {
                let json = {
                    let mut a = inner_host_audio.audio.lock().unwrap();
                    if a.session_token != session_token || a.device_id.is_none() {
                        return;
                    }
                    if a.on_host_audio_state(volume, muted) {
                        serde_json::to_string(&a.to_json()).ok()
                    } else {
                        None
                    }
                };
                if let Some(json) = json {
                    inner_host_audio.cb.on_audio_state(session_token, &json);
                }
            }),
        }
    }

    /// Serializes `Msg::Audio` construction and session send under `session -> audio` lock
    /// order so concurrent route-rate updates and option/volume setters cannot revert each other.
    fn send_current_audio_cfg(&self) {
        let sess = self.inner.session.lock().unwrap();
        if let Some(s) = sess.as_ref() {
            let cfg = self.inner.audio.lock().unwrap().to_cfg();
            s.send(Msg::Audio(cfg));
        }
    }

    /// Sets the app-wide playback gate without rewriting any device's audio preferences.
    pub fn set_audio_allowed(&self, allowed: bool) {
        {
            let mut a = self.inner.audio.lock().unwrap();
            if a.allowed == allowed {
                return;
            }
            a.allowed = allowed;
            self.inner.audio_runtime.set_enabled(a.playback_enabled());
            self.inner.audio_runtime.request_reset();
        }
        self.send_current_audio_cfg();
    }

    pub fn set_audio_device_rate(&self, rate_hz: i32) {
        let rate = if rate_hz <= 0 {
            0
        } else {
            normalize_lossless_rate(rate_hz as u32)
        };
        {
            let mut a = self.inner.audio.lock().unwrap();
            if a.device_max_rate_hz == rate {
                return;
            }
            a.device_max_rate_hz = rate;
        }
        self.send_current_audio_cfg();
    }

    pub fn toggle_audio_enabled(&self) {
        let (token, device_id, pref, json) = {
            let mut a = self.inner.audio.lock().unwrap();
            a.enabled = !a.enabled;
            if a.enabled && a.volume == 0 {
                a.volume = a.last_nonzero_vol.max(1);
            }
            self.inner.audio_runtime.set_enabled(a.playback_enabled());
            self.inner.audio_runtime.set_volume(a.volume);
            (
                a.session_token,
                a.device_id.clone(),
                a.to_pref(),
                serde_json::to_string(&a.to_json()).ok(),
            )
        };
        if let Some(dev_id) = device_id {
            self.inner.store.lock().unwrap().save_audio_pref(&dev_id, |p| {
                *p = pref;
            });
        }
        self.send_current_audio_cfg();
        if let Some(json) = json {
            self.inner.cb.on_audio_state(token, &json);
        }
    }

    pub fn set_audio_volume(&self, volume: i32, commit: bool) {
        let vol = volume.clamp(0, 100) as u8;
        let (token, device_id, persist_pref, send_cfg, changed, json) = {
            let mut a = self.inner.audio.lock().unwrap();
            let prev_vol = a.volume;
            let prev_en = a.enabled;
            let mut send_cfg = false;

            a.volume = vol;
            self.inner.audio_runtime.set_volume(vol);
            if vol > 0 {
                a.last_nonzero_vol = vol;
                if !a.enabled {
                    a.enabled = true;
                    self.inner.audio_runtime.set_enabled(a.playback_enabled());
                    send_cfg = true;
                }
            }

            if commit && a.volume == 0 {
                if a.enabled {
                    a.enabled = false;
                    self.inner.audio_runtime.set_enabled(false);
                    send_cfg = true;
                }
                a.volume = a.last_nonzero_vol.max(1);
                self.inner.audio_runtime.set_volume(a.volume);
            }

            let changed = commit || a.volume != prev_vol || a.enabled != prev_en;
            let persist_pref = if commit { Some(a.to_pref()) } else { None };
            (
                a.session_token,
                a.device_id.clone(),
                persist_pref,
                send_cfg,
                changed,
                if changed {
                    serde_json::to_string(&a.to_json()).ok()
                } else {
                    None
                },
            )
        };

        if let (Some(dev_id), Some(pref)) = (device_id, persist_pref) {
            self.inner.store.lock().unwrap().save_audio_pref(&dev_id, |p| {
                *p = pref;
            });
        }
        if send_cfg {
            self.send_current_audio_cfg();
        }
        if changed
            && let Some(json) = json
        {
            self.inner.cb.on_audio_state(token, &json);
        }
    }

    pub fn set_host_audio_volume(&self, volume: i32, commit: bool) {
        let vol = volume.clamp(0, 100) as u8;
        let now = Instant::now();
        let (token, device_id, persist_pref, send_cfg, json) = {
            let mut a = self.inner.audio.lock().unwrap();
            let prev_display = a.display_host_volume();
            let prev_muted = a.is_host_muted();
            let prev_last_nz = a.last_nonzero_host_vol;

            a.set_host_volume_target(vol);
            a.host_vol_dragging = !commit;
            a.last_host_vol_cmd_at = Some(now);

            let val_changed = a.last_host_vol_sent_val != Some(vol);
            let throttle_elapsed = a
                .last_host_vol_sent
                .is_none_or(|t| now.saturating_duration_since(t) >= HOST_VOL_THROTTLE);
            let should_send = val_changed && (commit || vol == 0 || throttle_elapsed);
            if should_send {
                a.last_host_vol_sent = Some(now);
                a.last_host_vol_sent_val = Some(vol);
            }

            let changed = commit
                || a.display_host_volume() != prev_display
                || a.is_host_muted() != prev_muted
                || a.last_nonzero_host_vol != prev_last_nz;
            let persist_pref = if commit { Some(a.to_pref()) } else { None };
            (
                a.session_token,
                a.device_id.clone(),
                persist_pref,
                should_send,
                if changed {
                    serde_json::to_string(&a.to_json()).ok()
                } else {
                    None
                },
            )
        };

        if let (Some(dev_id), Some(pref)) = (device_id, persist_pref) {
            self.inner.store.lock().unwrap().save_audio_pref(&dev_id, |p| {
                *p = pref;
            });
        }
        if send_cfg {
            self.send_current_audio_cfg();
        }
        if let Some(json) = json {
            self.inner.cb.on_audio_state(token, &json);
        }
    }

    pub fn toggle_host_audio_mute(&self) {
        let now = Instant::now();
        let (token, device_id, pref, json) = {
            let mut a = self.inner.audio.lock().unwrap();
            let cur = a.display_host_volume();
            if cur > 0 {
                a.last_nonzero_host_vol = cur;
                a.set_host_volume_target(0);
            } else {
                let restore = a.last_nonzero_host_vol.clamp(1, 100);
                a.set_host_volume_target(restore);
            }
            a.host_vol_dragging = false;
            a.last_host_vol_cmd_at = Some(now);
            a.last_host_vol_sent = Some(now);
            a.last_host_vol_sent_val = Some(a.host_volume);
            (
                a.session_token,
                a.device_id.clone(),
                a.to_pref(),
                serde_json::to_string(&a.to_json()).ok(),
            )
        };
        if let Some(dev_id) = device_id {
            self.inner.store.lock().unwrap().save_audio_pref(&dev_id, |p| {
                *p = pref;
            });
        }
        self.send_current_audio_cfg();
        if let Some(json) = json {
            self.inner.cb.on_audio_state(token, &json);
        }
    }

    pub fn set_audio_options(&self, lossless: bool, channels: i32) {
        let ch = channels.clamp(1, 2) as u8;
        let (token, device_id, pref, json) = {
            let mut a = self.inner.audio.lock().unwrap();
            if a.lossless == lossless && a.channels == ch {
                return;
            }
            a.lossless = lossless;
            a.channels = ch;
            (
                a.session_token,
                a.device_id.clone(),
                a.to_pref(),
                serde_json::to_string(&a.to_json()).ok(),
            )
        };
        if let Some(dev_id) = device_id {
            self.inner.store.lock().unwrap().save_audio_pref(&dev_id, |p| {
                *p = pref;
            });
        }
        self.send_current_audio_cfg();
        if let Some(json) = json {
            self.inner.cb.on_audio_state(token, &json);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_state_json_uses_exact_camel_case_keys() {
        let st = AudioEngineState {
            session_token: 0,
            device_id: Some("dev".into()),
            allowed: true,
            enabled: true,
            volume: 75,
            last_nonzero_vol: 75,
            channels: 2,
            lossless: true,
            active_rate_hz: 96_000,
            device_max_rate_hz: 192_000,
            host_volume: 0,
            reported_host_vol: Some(65),
            reported_host_muted: Some(true),
            last_nonzero_host_vol: 65,
            host_vol_dragging: false,
            last_host_vol_sent: None,
            last_host_vol_sent_val: None,
            last_host_vol_cmd_at: None,
        };
        let json = serde_json::to_string(&st.to_json()).unwrap();
        assert_eq!(
            json,
            r#"{"enabled":true,"volume":75,"lastNonzeroVol":75,"channels":2,"lossless":true,"activeRateHz":96000,"hostVolume":0,"hostLastNonzeroVol":65}"#
        );
    }

    #[test]
    fn playback_opt_in_does_not_overwrite_device_audio_preference() {
        let mut st = AudioEngineState { allowed: false, ..Default::default() };
        assert!(!st.to_cfg().enabled);
        assert!(st.to_pref().enabled);
        st.allowed = true;
        assert!(st.to_cfg().enabled);
        st.enabled = false;
        assert!(!st.to_cfg().enabled);
    }

    #[test]
    fn muted_host_report_is_not_a_mute_or_unmute_command() {
        let mut st = AudioEngineState {
            host_volume: 42,
            last_host_vol_sent_val: Some(42),
            ..Default::default()
        };
        assert!(st.on_host_audio_state(73, true));
        assert_eq!(st.to_json().host_volume, 0);
        assert_eq!(st.to_json().host_last_nonzero_vol, 73);
        assert_eq!(st.last_host_vol_sent_val, None);
        assert!(!st.on_host_audio_state(73, true));
        st.lossless = true;
        assert_eq!(st.to_pref().host_volume, HOST_VOL_UNCHANGED);
        assert_eq!(st.to_cfg().host_volume, HOST_VOL_UNCHANGED);
        assert!(st.on_host_audio_state(68, false));
        assert_eq!(st.to_json().host_volume, 68);
        assert_eq!(st.to_cfg().host_volume, 68);
        assert!(st.on_host_audio_state(68, true));
        st.set_host_volume_target(42);
        st.host_vol_dragging = true;
        assert!(!st.on_host_audio_state(68, true));
        assert_eq!(st.to_json().host_volume, 42);
        assert_eq!(st.to_cfg().host_volume, 42);

        let mut unset = AudioEngineState::default();
        assert!(unset.on_host_audio_state(51, true));
        assert_eq!(unset.to_json().host_volume, 0);
        assert!(unset.on_host_audio_state(51, false));
        assert_eq!(unset.to_json().host_volume, 51);
        assert_eq!(unset.to_pref().host_volume, HOST_VOL_UNCHANGED);
        assert_eq!(unset.to_cfg().host_volume, HOST_VOL_UNCHANGED);
    }

    #[test]
    fn display_host_volume_handles_unchanged_reported_and_explicit() {
        let mut st = AudioEngineState::default();
        assert_eq!(st.display_host_volume(), 100);
        assert!(!st.is_host_muted());

        st.reported_host_vol = Some(62);
        st.reported_host_muted = Some(false);
        assert_eq!(st.display_host_volume(), 62);
        assert!(!st.is_host_muted());

        st.reported_host_muted = Some(true);
        assert_eq!(st.display_host_volume(), 0);
        assert!(st.is_host_muted());

        st.set_host_volume_target(40);
        assert_eq!(st.display_host_volume(), 40);
        assert!(!st.is_host_muted());
        assert_eq!(st.to_cfg().host_volume, 40);

        st.set_host_volume_target(0);
        assert_eq!(st.display_host_volume(), 0);
        assert!(st.is_host_muted());
        assert_eq!(st.to_cfg().host_volume, 0);
    }
}
