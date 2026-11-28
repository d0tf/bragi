use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeMode {
    SkaldDark,
    VellumLight,
}

impl Default for ThemeMode {
    fn default() -> Self {
        Self::SkaldDark
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum QualityPreference {
    Auto,
    Best,
    High,
    Medium,
    Low,
}

impl Default for QualityPreference {
    fn default() -> Self {
        Self::Auto
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum CodecPreference {
    Auto,
    Opus,
    Aac,
}

impl Default for CodecPreference {
    fn default() -> Self {
        Self::Auto
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum LyricsProviderId {
    Lrclib,
    Ytmusic,
}

impl Default for LyricsProviderId {
    fn default() -> Self {
        Self::Lrclib
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum DiscordStatusDisplay {
    App,
    Artist,
    Title,
}

impl Default for DiscordStatusDisplay {
    fn default() -> Self {
        Self::Title
    }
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

#[derive(Debug, Clone, Serialize, Deserialize)]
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncedLyricsConfig {
    pub enabled: bool,
    pub preferred_provider: LyricsProviderId,
    pub show_time_codes: bool,
    pub show_inexact: bool,
    pub ambient_backdrop: bool,
    pub show_romanization: bool,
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
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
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
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            minimize_to_tray: false,
            close_to_tray: true,
            start_at_login: false,
            resume_last_session: true,
            auto_discover_radio: true,
        }
    }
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
}

impl AppConfig {
    pub fn load_from_file(path: &Path) -> Self {
        let mut cfg = match std::fs::read_to_string(path) {
            Ok(raw) => serde_json::from_str::<AppConfig>(&raw).unwrap_or_default(),
            Err(_) => Self::default(),
        };
        // Do Not Track privacy protections are always active by default and cannot be disabled.
        cfg.do_not_track = DoNotTrackConfig::default();
        cfg
    }

    pub fn save_to_file(&self, path: &Path) -> Result<(), std::io::Error> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
        std::fs::write(path, json)
    }
}
