//! Non-secret UI preferences only. Language/theme needed before engine start stay native.
use super::*;
use serde_json::Value;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TouchMode { #[default] Trackpad, Direct }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScreenOrientation { #[default] Auto, Landscape, Portrait }

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OnboardingPrefs {
    pub seen_hub_fling_v2: bool,
    pub seen_fs_touch_v2: bool,
    pub seen_morph_kb_v2: bool,
    pub seen_gamepad_v2: bool,
    pub force_replay: bool,
}

/// None inherits the global value; Some(0) and Some(false) are explicit choices.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StreamOverrides {
    pub res: Option<i64>,
    pub fps: Option<i64>,
    pub mbps: Option<i64>,
    pub yuv444: Option<bool>,
    pub relay_only: Option<bool>,
    pub relay_tcp: Option<bool>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamSettings {
    pub res: i64,
    pub fps: i64,
    pub mbps: i64,
    pub yuv444: bool,
    pub relay_only: bool,
    #[serde(default)]
    pub relay_tcp: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MobilePrefs {
    pub touch_mode: TouchMode,
    pub fullscreen_orientation: ScreenOrientation,
    #[serde(default = "default_true")]
    pub easytier_ipv6: bool,
    pub native_multi_touch: bool,
    pub clipboard_sync_enabled: bool,
    pub show_stats_hud: bool,
    pub scroll_speed_pct: u16,
    pub trackpad_sensitivity_pct: u16,
    pub onboarding: OnboardingPrefs,
    pub stream_defaults: StreamOverrides,
    pub device_streams: BTreeMap<EndpointId, StreamOverrides>,
}

impl Default for MobilePrefs {
    fn default() -> Self {
        Self {
            touch_mode: TouchMode::Trackpad, fullscreen_orientation: ScreenOrientation::Auto,
            easytier_ipv6: true, native_multi_touch: false, clipboard_sync_enabled: true, show_stats_hud: false,
            scroll_speed_pct: Self::DEFAULT_SCROLL_SPEED_PCT,
            trackpad_sensitivity_pct: Self::DEFAULT_TRACKPAD_SENSITIVITY_PCT,
            onboarding: Default::default(), stream_defaults: Default::default(), device_streams: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum NativePrefSource { Android, Ios, Harmony }

impl MobilePrefs {
    pub const DEFAULT_SCROLL_SPEED_PCT: u16 = 100;
    pub const MIN_SCROLL_SPEED_PCT: u16 = 50;
    pub const MAX_SCROLL_SPEED_PCT: u16 = 500;

    pub const DEFAULT_TRACKPAD_SENSITIVITY_PCT: u16 = 100;
    pub const MIN_TRACKPAD_SENSITIVITY_PCT: u16 = 50;
    pub const MAX_TRACKPAD_SENSITIVITY_PCT: u16 = 500;

    pub fn normalize_trackpad_sensitivity_pct(pct: u16) -> u16 {
        pct.clamp(Self::MIN_TRACKPAD_SENSITIVITY_PCT, Self::MAX_TRACKPAD_SENSITIVITY_PCT)
    }

    pub fn trackpad_sensitivity(&self) -> f32 {
        f32::from(Self::normalize_trackpad_sensitivity_pct(self.trackpad_sensitivity_pct)) / 100.0
    }

    pub fn normalize_scroll_speed_pct(pct: u16) -> u16 {
        pct.clamp(Self::MIN_SCROLL_SPEED_PCT, Self::MAX_SCROLL_SPEED_PCT)
    }

    pub fn scroll_scale(&self) -> f32 {
        f32::from(Self::normalize_scroll_speed_pct(self.scroll_speed_pct)) / 100.0
    }
    pub fn stream(&self, peer: Option<&EndpointId>) -> StreamSettings {
        let local = peer.and_then(|id| self.device_streams.get(id)).copied().unwrap_or_default();
        let global = self.stream_defaults;
        let preset = |value: Option<i64>, allowed: &[i64]| value.filter(|n| allowed.contains(n)).unwrap_or(0);
        StreamSettings {
            res: preset(local.res.or(global.res), &[1, 720, 1080, 1440]),
            fps: preset(local.fps.or(global.fps), &[15, 30, 60, 90, 120, 144]),
            mbps: preset(local.mbps.or(global.mbps), &[2, 5, 10, 20, 40, 80]),
            yuv444: local.yuv444.or(global.yuv444).unwrap_or(false),
            relay_only: local.relay_only.or(global.relay_only).unwrap_or(false),
            relay_tcp: local.relay_tcp.or(global.relay_tcp).unwrap_or(false),
        }
    }

    /// Project only these named native keys. For Harmony's prefs_json the adapter
    /// supplies individual scalar fields from loaded preferences, never a whole record or secure store.
    /// peers includes IDs with legacy quality keys, not just currently online devices.
    pub fn from_native(source: NativePrefSource, peers: &[EndpointId], read: impl Fn(&str, &str) -> Option<Value>) -> Self {
        let ios = source == NativePrefSource::Ios;
        let harmony = source == NativePrefSource::Harmony;
        let app = if ios { "UserDefaults" } else if harmony { "rc_app_prefs/prefs_json" } else { "rc_settings" };
        let quality = if ios { app } else { "rc_quality_prefs" };
        let setting = |snake, camel| read(app, if harmony { camel } else { snake });
        let flag = |v: Option<Value>| v.and_then(|v| v.as_bool());
        let mut prefs = Self {
            touch_mode: setting("touch_mode", "touchMode").and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default(),
            fullscreen_orientation: setting("fullscreen_orientation", "fullscreenOrientation")
                .and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default(),
            native_multi_touch: flag(setting("native_multi_touch", "nativeMultiTouch")).unwrap_or(false),
            clipboard_sync_enabled: flag(setting("clipboard_sync_enabled", "clipboardSyncEnabled")).unwrap_or(true),
            show_stats_hud: flag(if harmony { read(app, "showStatsHud") } else { read(quality, "show_stats_hud") }).unwrap_or(false),
            ..Self::default()
        };

        let stream = |peer: Option<&EndpointId>| {
            let prefix = match peer {
                Some(id) if ios => format!("device.{id}."),
                Some(id) => format!("dev_{id}_"),
                None => String::new(),
            };
            let field = |name: &str| {
                let q = if ios && !matches!(name, "relay_only" | "relay_tcp") { "quality_" } else { "" };
                read(quality, &format!("{prefix}{q}{name}"))
            };
            let number = |name| field(name).and_then(|v| v.as_i64());
            StreamOverrides {
                res: number("res"), fps: number("fps"), mbps: number("mbps"),
                yuv444: if harmony || ios { None } else { flag(field("yuv444")) },
                relay_only: flag(field("relay_only")),
                relay_tcp: flag(field("relay_tcp")),
            }
        };
        if ios { prefs.stream_defaults = stream(None); }
        for id in peers {
            let local = stream(Some(id));
            if local != StreamOverrides::default() { prefs.device_streams.insert(*id, local); }
        }
        if !ios {
            let guide = |key: &str| flag(read("rc_onboarding_v2", key)).unwrap_or(false);
            let seen = |key: &str| guide(&format!("seen_{key}")) || (harmony && guide(key));
            prefs.onboarding = OnboardingPrefs {
                seen_hub_fling_v2: seen("hub_fling_v2"), seen_fs_touch_v2: seen("fs_touch_v2"),
                seen_morph_kb_v2: seen("morph_kb_v2"), seen_gamepad_v2: seen("gamepad_v2"),
                force_replay: guide("force_replay"),
            };
        }
        prefs
    }
}

impl Store {
    /// Import once. Some(default) after a reset is intentional: never resurrect legacy values.
    pub fn import_mobile_prefs(&mut self, load: impl FnOnce() -> Result<MobilePrefs>) -> Result<()> {
        if self.data.mobile_prefs.is_none() { self.save_mobile_prefs(load()?)?; }
        Ok(())
    }

    pub fn save_mobile_prefs(&mut self, prefs: MobilePrefs) -> Result<()> {
        if self.data.mobile_prefs.as_ref() == Some(&prefs) { return Ok(()); }
        let before = self.data.mobile_prefs.replace(prefs);
        if let Err(err) = self.write_atomic() {
            self.data.mobile_prefs = before;
            return Err(err);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn temp() -> PathBuf {
        std::env::temp_dir().join(format!("rc-mobile-prefs-{}", SecretKey::generate().public()))
    }

    #[test]
    fn easytier_ipv6_defaults_on_for_old_storage_and_round_trips_off() {
        let mut prefs: MobilePrefs = serde_json::from_value(json!({"touch_mode":"direct"})).unwrap();
        assert!(prefs.easytier_ipv6);
        prefs.easytier_ipv6 = false;
        let dir = temp();
        Store::load(&dir).unwrap().1.save_mobile_prefs(prefs.clone()).unwrap();
        assert_eq!(Store::load(&dir).unwrap().1.data.mobile_prefs, Some(prefs));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn stream_fps_round_trips_supported_presets() {
        let mut prefs = MobilePrefs::default();
        for (fps, expected) in [(15, 15), (90, 90), (16, 0)] {
            prefs.stream_defaults.fps = Some(fps);
            let saved = serde_json::to_vec(&prefs).unwrap();
            let restored: MobilePrefs = serde_json::from_slice(&saved).unwrap();
            assert_eq!(restored.stream(None).fps, expected);
        }
    }

    #[test]
    fn ios_upgrade_keeps_sparse_overrides_and_reset_never_reimports() {
        let dir = temp();
        let a = SecretKey::from_bytes(&[1; 32]).public();
        let b = SecretKey::from_bytes(&[2; 32]).public();
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("store.json"), serde_json::to_vec(&json!({
            "devices": [{"id": a, "name":"Synthetic", "remembered":true}],
            "aliases": {(a.to_string()): "A"},
            "vdisplay_prefs": {(a.to_string()): {"custom_w": 2560}},
        })).unwrap()).unwrap();
        let reopen = || Store::load(&dir).unwrap().1;
        let mut store = reopen();
        assert!(store.data.mobile_prefs.is_none());
        let native = json!({
            "quality_res":1080, "quality_fps":90, "quality_mbps":20, "quality_yuv444":true,
            "relay_only":true, "relay_tcp":true, "touch_mode":"direct", "clipboard_sync_enabled":false,
            format!("device.{a}.quality_res"):0, format!("device.{a}.quality_yuv444"):true,
            format!("device.{a}.relay_only"):false, format!("device.{b}.relay_tcp"):false,
            format!("device.{b}.quality_mbps"):999, "app_language":"en",
        });
        store.import_mobile_prefs(|| Ok(MobilePrefs::from_native(NativePrefSource::Ios, &[a,b], |bucket,key| {
            assert_eq!(bucket, "UserDefaults");
            assert_ne!(key, "app_language");
            native.get(key).cloned()
        }))).unwrap();
        drop(store);
        let mut store = reopen();
        let mut prefs = store.data.mobile_prefs.clone().unwrap();
        assert_eq!(prefs.touch_mode, TouchMode::Direct);
        assert!(!prefs.clipboard_sync_enabled);
        assert_eq!(prefs.stream_defaults.yuv444, None);
        assert_eq!(prefs.device_streams[&a].yuv444, None);
        assert_eq!(prefs.stream(Some(&a)), StreamSettings {res:0, fps:90, mbps:20, yuv444:false, relay_only:false, relay_tcp:true});
        assert_eq!(prefs.stream(Some(&b)), StreamSettings {res:1080, fps:90, mbps:0, yuv444:false, relay_only:true, relay_tcp:false});
        prefs.stream_defaults.fps = Some(120);
        prefs.device_streams.get_mut(&a).unwrap().fps = Some(30);
        store.save_mobile_prefs(prefs).unwrap();
        drop(store);
        let mut store = reopen();
        let mut prefs = store.data.mobile_prefs.clone().unwrap();
        assert_eq!(prefs.stream(Some(&a)).fps, 30);
        assert_eq!(prefs.stream(Some(&b)).fps, 120);
        prefs.device_streams.remove(&a);
        store.save_mobile_prefs(prefs).unwrap();
        drop(store);
        let mut store = reopen();
        let prefs = store.data.mobile_prefs.as_ref().unwrap();
        assert_eq!(prefs.stream(Some(&a)), prefs.stream(None));
        assert_eq!(prefs.stream(Some(&b)).mbps, 0);
        store.save_mobile_prefs(MobilePrefs::default()).unwrap();
        drop(store);
        let mut store = reopen();
        store.import_mobile_prefs(|| panic!("reset must not import stale native data")).unwrap();
        assert_eq!(store.data.mobile_prefs, Some(MobilePrefs::default()));
        assert!(store.is_remembered(&a));
        assert_eq!(store.alias_for(&a.to_string()), Some("A"));
        assert_eq!(store.vdisplay_pref(&a.to_string()).custom_w, 2560);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn android_and_harmony_import_only_named_prefs_and_replay_round_trips() {
        let peer = SecretKey::from_bytes(&[3;32]).public();
        for source in [NativePrefSource::Android, NativePrefSource::Harmony] {
            let dir = temp();
            let harmony = source == NativePrefSource::Harmony;
            let app = if harmony { "rc_app_prefs/prefs_json" } else { "rc_settings" };
            let native = json!({
                (app): {"touchMode":"direct", "touch_mode":"direct", "fullscreen_orientation":"portrait",
                      "fullscreenOrientation":"portrait", "nativeMultiTouch":true, "native_multi_touch":true,
                      "showStatsHud":true, "language":"en"},
                "rc_quality_prefs": { format!("dev_{peer}_res"):1440, format!("dev_{peer}_fps"):144,
                    format!("dev_{peer}_mbps"):80, format!("dev_{peer}_relay_only"):true, format!("dev_{peer}_relay_tcp"):true,
                    format!("dev_{peer}_yuv444"):true, "show_stats_hud":true },
                "rc_onboarding_v2": {"seen_fs_touch_v2":true, "hub_fling_v2":true, "force_replay":true}
            });
            let mut store = Store::load(&dir).unwrap().1;
            store.import_mobile_prefs(|| Ok(MobilePrefs::from_native(source, &[peer], |bucket,key| {
                assert!(!["language","app_language","easyTierCode","easyTierCodeEnc","prefs_json"].contains(&key));
                native[bucket].get(key).cloned()
            }))).unwrap();
            drop(store);
            let mut store = Store::load(&dir).unwrap().1;
            let mut prefs = store.data.mobile_prefs.clone().unwrap();
            assert_eq!(prefs.stream(None), StreamSettings::default());
            assert_eq!(prefs.stream(Some(&peer)), StreamSettings {res:1440,fps:144,mbps:80,yuv444:!harmony,relay_only:true,relay_tcp:true});
            assert_eq!(prefs.touch_mode, TouchMode::Direct);
            assert_eq!(prefs.fullscreen_orientation, ScreenOrientation::Portrait);
            assert!(prefs.native_multi_touch && prefs.show_stats_hud && prefs.clipboard_sync_enabled);
            assert!(prefs.onboarding.seen_fs_touch_v2 && prefs.onboarding.force_replay);
            assert_eq!(prefs.onboarding.seen_hub_fling_v2, harmony);
            prefs.onboarding = OnboardingPrefs { force_replay:true, ..Default::default() };
            store.save_mobile_prefs(prefs.clone()).unwrap();
            drop(store);
            assert_eq!(Store::load(&dir).unwrap().1.data.mobile_prefs.unwrap(), prefs);
            fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn import_failure_does_not_consume_native_migration() {
        let dir = temp();
        let mut store = Store::load(&dir).unwrap().1;
        assert!(store.import_mobile_prefs(|| anyhow::bail!("native store not ready")).is_err());
        assert!(store.data.mobile_prefs.is_none());
        let tmp = dir.join("store.json.tmp");
        fs::create_dir(&tmp).unwrap();
        assert!(store.import_mobile_prefs(|| Ok(MobilePrefs::default())).is_err());
        assert!(store.data.mobile_prefs.is_none());
        fs::remove_dir(tmp).unwrap();
        store.import_mobile_prefs(|| Ok(MobilePrefs::default())).unwrap();
        drop(store);
        assert_eq!(Store::load(&dir).unwrap().1.data.mobile_prefs, Some(MobilePrefs::default()));
        fs::remove_dir_all(dir).unwrap();
    }
}
