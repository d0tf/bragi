use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

static ATOMIC_WRITE_SEQ: AtomicU64 = AtomicU64::new(0);

/// Atomically write `contents` to `path` by writing to a unique sibling temp file,
/// syncing it to disk, and renaming it over `path`.
pub fn atomic_write_file(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }

    let seq = ATOMIC_WRITE_SEQ.fetch_add(1, Ordering::Relaxed);
    let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("bragi");
    let tmp_path = path.with_file_name(format!(".{file_name}.{}.{seq}.tmp", std::process::id()));

    let write_res = (|| -> std::io::Result<()> {
        let mut file = std::fs::File::create(&tmp_path)?;
        file.write_all(contents)?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err);
    }

    if let Err(err) = std::fs::rename(&tmp_path, path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err);
    }

    Ok(())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeMode {
    #[default]
    SkaldDark,
    VellumLight,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum QualityPreference {
    #[default]
    Auto,
    Best,
    High,
    Medium,
    Low,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum CodecPreference {
    #[default]
    Auto,
    Opus,
    Aac,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum LyricsProviderId {
    #[default]
    Lrclib,
    Ytmusic,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum DiscordStatusDisplay {
    App,
    Artist,
    #[default]
    Title,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum FilterType {
    Lowshelf,
    Peaking,
    Highshelf,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EqBandConfig {
    pub freq_hz: f32,
    pub gain_db: f32,
    pub q_factor: f32,
    pub filter_type: FilterType,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EqPreset {
    pub name: String,
    pub preamp_db: f32,
    pub bands: Vec<EqBandConfig>,
    pub builtin: bool,
}

pub const DEFAULT_BAND_FREQS: [f32; 10] = [
    32.0, 64.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
];

pub fn build_bands_from_gains(gains: [f32; 10]) -> Vec<EqBandConfig> {
    DEFAULT_BAND_FREQS
        .iter()
        .enumerate()
        .map(|(i, &freq)| EqBandConfig {
            freq_hz: freq,
            gain_db: gains[i],
            q_factor: if i == 0 || i == 9 { 0.707 } else { 1.414 },
            filter_type: if i == 0 {
                FilterType::Lowshelf
            } else if i == 9 {
                FilterType::Highshelf
            } else {
                FilterType::Peaking
            },
        })
        .collect()
}

pub fn builtin_eq_presets() -> Vec<EqPreset> {
    vec![
        EqPreset {
            name: "Flat".into(),
            preamp_db: 0.0,
            bands: build_bands_from_gains([0.0; 10]),
            builtin: true,
        },
        EqPreset {
            name: "Bass Booster".into(),
            preamp_db: -2.0,
            bands: build_bands_from_gains([5.5, 4.5, 3.0, 1.0, 0.0, 0.0, 0.5, 1.0, 1.0, 0.5]),
            builtin: true,
        },
        EqPreset {
            name: "Deep Sub-Bass".into(),
            preamp_db: -3.0,
            bands: build_bands_from_gains([7.5, 5.5, 2.5, 0.0, -0.5, 0.0, 0.5, 1.0, 1.5, 1.0]),
            builtin: true,
        },
        EqPreset {
            name: "Vocal Clarity".into(),
            preamp_db: -1.0,
            bands: build_bands_from_gains([-2.0, -1.5, -0.5, 1.0, 2.5, 3.5, 3.0, 1.5, 0.5, -0.5]),
            builtin: true,
        },
        EqPreset {
            name: "Acoustic".into(),
            preamp_db: -1.0,
            bands: build_bands_from_gains([1.5, 2.0, 1.5, 0.5, 1.0, 1.5, 2.5, 2.5, 2.0, 1.0]),
            builtin: true,
        },
        EqPreset {
            name: "Pop".into(),
            preamp_db: -1.5,
            bands: build_bands_from_gains([1.5, 3.0, 2.0, 0.5, -0.5, 1.0, 2.5, 3.0, 2.0, 1.5]),
            builtin: true,
        },
        EqPreset {
            name: "Rock".into(),
            preamp_db: -2.0,
            bands: build_bands_from_gains([3.5, 3.0, 1.5, -0.5, -1.5, 0.5, 2.5, 3.5, 3.0, 2.5]),
            builtin: true,
        },
        EqPreset {
            name: "Electronic".into(),
            preamp_db: -2.5,
            bands: build_bands_from_gains([5.0, 4.5, 2.0, 0.0, -1.0, 0.5, 1.5, 3.0, 4.0, 3.5]),
            builtin: true,
        },
        EqPreset {
            name: "Treble Boost".into(),
            preamp_db: -1.5,
            bands: build_bands_from_gains([0.0, 0.0, 0.0, 0.0, 0.5, 1.5, 2.5, 4.0, 5.0, 5.5]),
            builtin: true,
        },
        EqPreset {
            name: "Late Night".into(),
            preamp_db: -1.5,
            bands: build_bands_from_gains([-2.5, -1.0, 1.5, 2.0, 1.5, 1.0, 0.5, -0.5, -1.5, -2.5]),
            builtin: true,
        },
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct EqualizerConfig {
    pub enabled: bool,
    pub bypass: bool,
    pub pro_mode: bool,
    pub preamp_db: f32,
    pub limiter_enabled: bool,
    pub auto_preamp: bool,
    pub active_preset: String,
    pub bands: Vec<EqBandConfig>,
    pub custom_presets: Vec<EqPreset>,
}

impl Default for EqualizerConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            bypass: false,
            pro_mode: false,
            preamp_db: 0.0,
            limiter_enabled: true,
            auto_preamp: true,
            active_preset: "Flat".into(),
            bands: build_bands_from_gains([0.0; 10]),
            custom_presets: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PreciseVolumeConfig {
    pub enabled: bool,
    pub step_percent: f32,
    pub exponential_curve: bool,
    pub arrows_shortcut: bool,
    pub global_volume_up: String,
    pub global_volume_down: String,
    pub saved_volume: f32,
}

impl Default for PreciseVolumeConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            step_percent: 2.0,
            exponential_curve: true,
            arrows_shortcut: true,
            global_volume_up: String::new(),
            global_volume_down: String::new(),
            saved_volume: 65.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct QualityChangerConfig {
    pub preference: QualityPreference,
    pub codec_preference: CodecPreference,
    pub yt_dlp_fallback: bool,
    pub yt_dlp_path: String,
}

impl Default for QualityChangerConfig {
    fn default() -> Self {
        Self {
            preference: QualityPreference::Auto,
            codec_preference: CodecPreference::Auto,
            yt_dlp_fallback: true,
            yt_dlp_path: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SponsorBlockConfig {
    pub enabled: bool,
    pub api_url: String,
    pub categories: Vec<String>,
    pub show_skip_toast: bool,
}

impl Default for SponsorBlockConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            api_url: "https://sponsor.ajay.app".into(),
            categories: vec![
                "music_offtopic".into(),
                "sponsor".into(),
                "intro".into(),
                "outro".into(),
                "interaction".into(),
                "selfpromo".into(),
            ],
            show_skip_toast: true,
        }
    }
}

fn default_false() -> bool {
    false
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncedLyricsConfig {
    pub enabled: bool,
    pub preferred_provider: LyricsProviderId,
    pub show_time_codes: bool,
    pub show_inexact: bool,
    pub ambient_backdrop: bool,
    pub show_romanization: bool,
    #[serde(default = "default_false")]
    pub romanization_default_applied: bool,
}

impl Default for SyncedLyricsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            preferred_provider: LyricsProviderId::Lrclib,
            show_time_codes: false,
            show_inexact: true,
            ambient_backdrop: false,
            show_romanization: true,
            romanization_default_applied: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct DiscordConfig {
    pub enabled: bool,
    pub auto_reconnect: bool,
    pub hide_duration_left: bool,
    pub activity_timeout_enabled: bool,
    pub clear_on_pause_timeout_secs: u64,
    pub status_display_type: DiscordStatusDisplay,
    pub show_listen_button: bool,
}

impl Default for DiscordConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            auto_reconnect: true,
            hide_duration_left: false,
            activity_timeout_enabled: true,
            clear_on_pause_timeout_secs: 600,
            status_display_type: DiscordStatusDisplay::Title,
            show_listen_button: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DoNotTrackConfig {
    pub enabled: bool,
    pub send_dnt_headers: bool,
    pub strip_tracking_params: bool,
    pub use_sponsorblock_hash_prefix: bool,
}

impl Default for DoNotTrackConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            send_dnt_headers: true,
            strip_tracking_params: true,
            use_sponsorblock_hash_prefix: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralConfig {
    pub minimize_to_tray: bool,
    pub close_to_tray: bool,
    pub start_at_login: bool,
    pub resume_last_session: bool,
    pub auto_discover_radio: bool,
    pub unload_webview_in_tray: bool,
    pub loudness_normalization: bool,
    pub audio_output_device: Option<String>,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            minimize_to_tray: false,
            close_to_tray: true,
            start_at_login: false,
            resume_last_session: true,
            auto_discover_radio: true,
            unload_webview_in_tray: true,
            loudness_normalization: false,
            audio_output_device: None,
        }
    }
}

pub(crate) fn normalize_audio_output_device(raw: Option<String>) -> Option<String> {
    raw.and_then(|s| {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppearanceConfig {
    pub theme: ThemeMode,
}

impl Default for AppearanceConfig {
    fn default() -> Self {
        Self {
            theme: ThemeMode::SkaldDark,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct PlaybackShortcutsConfig {
    pub play_pause: String,
    pub next_track: String,
    pub prev_track: String,
    pub seek_forward: String,
    pub seek_backward: String,
    pub toggle_mute: String,
    pub toggle_lyrics: String,
    pub toggle_queue: String,
    pub toggle_shuffle: String,
    pub cycle_repeat: String,
}

impl Default for PlaybackShortcutsConfig {
    fn default() -> Self {
        Self {
            play_pause: "Space".into(),
            next_track: "Shift+ArrowRight".into(),
            prev_track: "Shift+ArrowLeft".into(),
            seek_forward: "ArrowRight".into(),
            seek_backward: "ArrowLeft".into(),
            toggle_mute: "M".into(),
            toggle_lyrics: "L".into(),
            toggle_queue: "Q".into(),
            toggle_shuffle: "S".into(),
            cycle_repeat: "R".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct AudioCacheConfig {
    pub enabled: bool,
    pub max_size_mb: u32,
}

impl Default for AudioCacheConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            max_size_mb: 512,
        }
    }
}

impl AudioCacheConfig {
    pub fn max_bytes(&self) -> u64 {
        (self.max_size_mb.clamp(64, 4096) as u64) * 1024 * 1024
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AppConfig {
    pub general: GeneralConfig,
    pub appearance: AppearanceConfig,
    pub equalizer: EqualizerConfig,
    pub precise_volume: PreciseVolumeConfig,
    pub quality_changer: QualityChangerConfig,
    pub sponsorblock: SponsorBlockConfig,
    pub synced_lyrics: SyncedLyricsConfig,
    pub discord: DiscordConfig,
    pub do_not_track: DoNotTrackConfig,
    pub shortcuts: PlaybackShortcutsConfig,
    pub audio_cache: AudioCacheConfig,
}

impl AppConfig {
    pub fn load_from_file(path: &Path) -> Self {
        let mut migrated_romanization = false;
        let mut cfg = match std::fs::read_to_string(path) {
            Ok(raw) => serde_json::from_str::<AppConfig>(&raw).unwrap_or_default(),
            Err(_) => Self::default(),
        };
        // Do Not Track privacy protections are always active by default and cannot be disabled.
        cfg.do_not_track = DoNotTrackConfig::default();
        // Sensible defaults removed from Settings UI are always active.
        cfg.general.auto_discover_radio = true;
        cfg.precise_volume.arrows_shortcut = true;
        cfg.quality_changer.yt_dlp_fallback = true;
        cfg.discord.auto_reconnect = true;
        // One-time upgrade for pre-existing configs saved when Romaji defaulted to off in Settings.
        // Once migrated, toggling Romaji in LyricsToolbar still persists cleanly across restarts.
        if !cfg.synced_lyrics.romanization_default_applied {
            cfg.synced_lyrics.show_romanization = true;
            cfg.synced_lyrics.romanization_default_applied = true;
            migrated_romanization = true;
        }
        cfg.general.audio_output_device =
            normalize_audio_output_device(cfg.general.audio_output_device);
        if crate::ytm::validate_yt_dlp_path(&cfg.quality_changer.yt_dlp_path).is_err() {
            tracing::warn!(
                "Ignoring invalid persisted yt_dlp_path in config; resetting to default"
            );
            cfg.quality_changer.yt_dlp_path.clear();
        }
        if crate::plugins::sponsorblock::validate_sponsorblock_url(&cfg.sponsorblock.api_url)
            .is_err()
        {
            tracing::warn!(
                "Ignoring invalid persisted SponsorBlock URL in config; resetting to default"
            );
            cfg.sponsorblock.api_url = SponsorBlockConfig::default().api_url;
        }
        if migrated_romanization && path.exists() {
            let _ = cfg.save_to_file(path);
        }
        cfg
    }

    pub fn save_to_file(&self, path: &Path) -> Result<(), std::io::Error> {
        let json = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        atomic_write_file(path, json.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::{AppConfig, AudioCacheConfig, PlaybackShortcutsConfig, atomic_write_file};
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(0);

    fn make_temp_dir(label: &str) -> std::path::PathBuf {
        let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "bragi-config-test-{label}-{}-{seq}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp test dir");
        dir
    }

    #[test]
    fn atomic_write_file_creates_and_overwrites_without_leaving_temp_files() {
        let dir = make_temp_dir("atomic");
        let cfg_path = dir.join("config.json");

        atomic_write_file(&cfg_path, b"{\"first\":1}").expect("initial atomic write");
        atomic_write_file(&cfg_path, b"{\"second\":2}").expect("overwrite atomic write");

        assert_eq!(
            std::fs::read_to_string(&cfg_path).expect("read config.json"),
            "{\"second\":2}"
        );

        let entries: Vec<String> = std::fs::read_dir(&dir)
            .expect("read temp dir")
            .map(|e| {
                e.expect("dir entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(entries, vec!["config.json".to_string()]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_and_load_config_roundtrips_via_atomic_write() {
        let dir = make_temp_dir("roundtrip");
        let cfg_path = dir.join("config.json");

        let mut cfg = AppConfig::default();
        cfg.precise_volume.saved_volume = 42.5;
        cfg.precise_volume.enabled = false;
        cfg.do_not_track.enabled = false;
        cfg.do_not_track.send_dnt_headers = false;
        cfg.do_not_track.strip_tracking_params = false;
        cfg.do_not_track.use_sponsorblock_hash_prefix = false;

        cfg.save_to_file(&cfg_path).expect("save config");
        let loaded = AppConfig::load_from_file(&cfg_path);

        assert!((loaded.precise_volume.saved_volume - 42.5).abs() < f32::EPSILON);
        assert!(!loaded.precise_volume.enabled);
        assert!(loaded.do_not_track.enabled);
        assert!(loaded.do_not_track.send_dnt_headers);
        assert!(loaded.do_not_track.strip_tracking_params);
        assert!(loaded.do_not_track.use_sponsorblock_hash_prefix);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_config_without_shortcuts_deserializes_with_defaults() {
        let dir = make_temp_dir("legacy-shortcuts");
        let cfg_path = dir.join("config.json");

        // Simulate a legacy config.json that predates the `shortcuts` field.
        let legacy_json = r#"{
            "general": { "close_to_tray": false },
            "precise_volume": { "saved_volume": 55.0 }
        }"#;
        atomic_write_file(&cfg_path, legacy_json.as_bytes()).expect("write legacy config");

        let loaded_legacy = AppConfig::load_from_file(&cfg_path);
        assert!(!loaded_legacy.general.close_to_tray);
        assert!((loaded_legacy.precise_volume.saved_volume - 55.0).abs() < f32::EPSILON);
        assert_eq!(loaded_legacy.shortcuts, PlaybackShortcutsConfig::default());

        // Verify customized bindings round-trip cleanly via save_to_file / load_from_file.
        let mut custom = loaded_legacy;
        custom.shortcuts.play_pause = "K".into();
        custom.shortcuts.next_track = "Ctrl+Alt+N".into();
        custom.shortcuts.toggle_mute = String::new();
        custom
            .save_to_file(&cfg_path)
            .expect("save custom shortcuts");

        let reloaded = AppConfig::load_from_file(&cfg_path);
        assert_eq!(reloaded.shortcuts.play_pause, "K");
        assert_eq!(reloaded.shortcuts.next_track, "Ctrl+Alt+N");
        assert_eq!(reloaded.shortcuts.toggle_mute, "");
        assert_eq!(
            reloaded.shortcuts.prev_track,
            PlaybackShortcutsConfig::default().prev_track
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn audio_cache_config_clamps_budget_and_deserializes_legacy_defaults() {
        let low = AudioCacheConfig {
            enabled: true,
            max_size_mb: 10,
        };
        assert_eq!(low.max_bytes(), 64 * 1024 * 1024);

        let high = AudioCacheConfig {
            enabled: true,
            max_size_mb: 99_999,
        };
        assert_eq!(high.max_bytes(), 4096 * 1024 * 1024);

        let mid = AudioCacheConfig::default();
        assert!(mid.enabled);
        assert_eq!(mid.max_size_mb, 512);
        assert_eq!(mid.max_bytes(), 512 * 1024 * 1024);

        let dir = make_temp_dir("legacy-audio-cache");
        let cfg_path = dir.join("config.json");
        let legacy_json = r#"{ "general": { "resume_last_session": false } }"#;
        atomic_write_file(&cfg_path, legacy_json.as_bytes()).expect("write legacy config");

        let loaded = AppConfig::load_from_file(&cfg_path);
        assert!(!loaded.general.resume_last_session);
        assert_eq!(loaded.audio_cache, AudioCacheConfig::default());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_from_file_sanitizes_invalid_yt_dlp_path_and_sponsorblock_url() {
        let dir = make_temp_dir("sanitize-security-fields");
        let cfg_path = dir.join("config.json");
        let tampered_json = r#"{
            "quality_changer": {
                "yt_dlp_path": "\\\\evil\\share\\yt-dlp.exe"
            },
            "sponsorblock": {
                "api_url": "http://127.0.0.1:8080"
            }
        }"#;
        atomic_write_file(&cfg_path, tampered_json.as_bytes()).expect("write tampered config");

        let loaded = AppConfig::load_from_file(&cfg_path);
        assert_eq!(loaded.quality_changer.yt_dlp_path, "");
        assert_eq!(loaded.sponsorblock.api_url, "https://sponsor.ajay.app");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn general_config_unload_webview_in_tray_defaults_true_and_roundtrips() {
        let dir = make_temp_dir("unload-webview-tray");
        let cfg_path = dir.join("config.json");

        let legacy_json = r#"{ "general": { "close_to_tray": true } }"#;
        atomic_write_file(&cfg_path, legacy_json.as_bytes()).expect("write legacy config");

        let loaded_legacy = AppConfig::load_from_file(&cfg_path);
        assert!(loaded_legacy.general.unload_webview_in_tray);

        let mut disabled_cfg = loaded_legacy;
        disabled_cfg.general.unload_webview_in_tray = false;
        disabled_cfg
            .save_to_file(&cfg_path)
            .expect("save disabled config");

        let reloaded = AppConfig::load_from_file(&cfg_path);
        assert!(!reloaded.general.unload_webview_in_tray);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_from_file_normalizes_audio_output_device_whitespace() {
        let dir = make_temp_dir("audio-output-device-norm");
        let cfg_path = dir.join("config.json");

        let blank_json = r#"{ "general": { "audio_output_device": "   \t  " } }"#;
        atomic_write_file(&cfg_path, blank_json.as_bytes()).expect("write blank device config");
        let loaded_blank = AppConfig::load_from_file(&cfg_path);
        assert_eq!(loaded_blank.general.audio_output_device, None);

        let padded_json = r#"{ "general": { "audio_output_device": "  Speakers (USB DAC)  " } }"#;
        atomic_write_file(&cfg_path, padded_json.as_bytes()).expect("write padded device config");
        let loaded_padded = AppConfig::load_from_file(&cfg_path);
        assert_eq!(
            loaded_padded.general.audio_output_device.as_deref(),
            Some("Speakers (USB DAC)")
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_from_file_enforces_always_on_defaults_and_migrates_legacy_romanization_once() {
        let dir = make_temp_dir("always-on-defaults");
        let cfg_path = dir.join("config.json");

        // Legacy config saved before Romaji defaulted to on (missing `romanization_default_applied`)
        let legacy_json = r#"{
            "general": { "auto_discover_radio": false },
            "precise_volume": { "arrows_shortcut": false },
            "quality_changer": { "yt_dlp_fallback": false },
            "discord": { "auto_reconnect": false },
            "synced_lyrics": { "show_romanization": false }
        }"#;
        atomic_write_file(&cfg_path, legacy_json.as_bytes()).expect("write legacy config");

        let loaded = AppConfig::load_from_file(&cfg_path);
        assert!(loaded.general.auto_discover_radio);
        assert!(loaded.precise_volume.arrows_shortcut);
        assert!(loaded.quality_changer.yt_dlp_fallback);
        assert!(loaded.discord.auto_reconnect);
        assert!(loaded.synced_lyrics.show_romanization);
        assert!(loaded.synced_lyrics.romanization_default_applied);

        // Once migrated, explicitly turning Romaji off in LyricsToolbar persists across reloads.
        let mut user_disabled = loaded;
        user_disabled.synced_lyrics.show_romanization = false;
        user_disabled
            .save_to_file(&cfg_path)
            .expect("save user-disabled romanization");

        let reloaded = AppConfig::load_from_file(&cfg_path);
        assert!(!reloaded.synced_lyrics.show_romanization);
        assert!(reloaded.synced_lyrics.romanization_default_applied);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
