use crate::config::LyricsProviderId;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackItem {
    pub video_id: String,
    pub title: String,
    pub artist: String,
    pub artist_id: Option<String>,
    pub album: Option<String>,
    pub album_id: Option<String>,
    pub duration_secs: u32,
    pub thumbnail_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShelfItem {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub thumbnail_url: String,
    pub kind: String, // "track" | "album" | "playlist" | "artist"
    pub video_id: Option<String>,
    pub duration_secs: Option<u32>,
    #[serde(default)]
    pub artist_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HomeShelf {
    pub title: String,
    pub subtitle: Option<String>,
    pub items: Vec<ShelfItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CollectionDetail {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub thumbnail_url: String,
    pub kind: String,
    pub tracks: Vec<TrackItem>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub subscriber_count: Option<u64>,
    #[serde(default)]
    pub albums: Vec<ShelfItem>,
    #[serde(default)]
    pub singles: Vec<ShelfItem>,
    #[serde(default)]
    pub playlists: Vec<ShelfItem>,
    #[serde(default)]
    pub similar_artists: Vec<ShelfItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolvedVideoStream {
    pub url: String,
    pub content_length: u64,
    pub mime_type: String,
    #[serde(default)]
    pub user_agent: Option<String>,
    #[serde(default)]
    pub duration_secs: f64,
    #[serde(default)]
    pub is_music_video: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AmbientVideoInfo {
    pub key: String,
    pub mime_type: String,
    pub duration_secs: f64,
    pub is_music_video: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioStreamInfo {
    pub itag: u32,
    pub codec: String,
    pub bitrate_kbps: u32,
    pub sample_rate: u32,
    pub quality_label: String,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolvedAudioStream {
    pub info: AudioStreamInfo,
    pub url: String,
    pub content_length: u64,
    pub mime_type: String,
    #[serde(default)]
    pub user_agent: Option<String>,
    #[serde(default)]
    pub duration_secs: f64,
    #[serde(default)]
    pub loudness_db: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AudioCacheStats {
    pub entry_count: usize,
    pub total_bytes: u64,
    pub max_bytes: u64,
    pub cache_dir: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AudioOutputDevice {
    pub name: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SponsorSegment {
    pub uuid: String,
    pub category: String,
    pub start: f64,
    pub end: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LastSessionSnapshot {
    pub current_track: TrackItem,
    pub position_secs: f64,
    pub duration_secs: f64,
    pub queue: Vec<TrackItem>,
    pub queue_index: usize,
    pub repeat_mode: String,
    pub shuffle: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerStateSnapshot {
    pub current_track: Option<TrackItem>,
    pub is_playing: bool,
    pub is_buffering: bool,
    pub position_secs: f64,
    pub duration_secs: f64,
    pub volume_percent: f32,
    pub is_muted: bool,
    pub repeat_mode: String, // "off" | "all" | "one"
    pub shuffle: bool,
    pub active_stream: Option<AudioStreamInfo>,
    pub available_streams: Vec<AudioStreamInfo>,
    pub queue: Vec<TrackItem>,
    pub queue_index: usize,
    pub sponsor_segments: Vec<SponsorSegment>,
    pub error_message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerControlsPatch {
    pub is_playing: bool,
    pub is_buffering: bool,
    pub position_secs: f64,
    pub duration_secs: f64,
    pub volume_percent: f32,
    pub is_muted: bool,
    pub repeat_mode: String,
    pub shuffle: bool,
    pub error_message: Option<String>,
}

impl PlayerStateSnapshot {
    pub fn controls_patch(&self) -> PlayerControlsPatch {
        PlayerControlsPatch {
            is_playing: self.is_playing,
            is_buffering: self.is_buffering,
            position_secs: self.position_secs,
            duration_secs: self.duration_secs,
            volume_percent: self.volume_percent,
            is_muted: self.is_muted,
            repeat_mode: self.repeat_mode.clone(),
            shuffle: self.shuffle,
            error_message: self.error_message.clone(),
        }
    }
}

impl Default for PlayerStateSnapshot {
    fn default() -> Self {
        Self {
            current_track: None,
            is_playing: false,
            is_buffering: false,
            position_secs: 0.0,
            duration_secs: 0.0,
            volume_percent: 65.0,
            is_muted: false,
            repeat_mode: "off".into(),
            shuffle: false,
            active_stream: None,
            available_streams: Vec::new(),
            queue: Vec::new(),
            queue_index: 0,
            sponsor_segments: Vec::new(),
            error_message: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LyricWord {
    pub time_ms: u64,
    pub end_ms: u64,
    pub word: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LyricLine {
    pub time_ms: u64,
    pub duration_ms: u64,
    pub text: String,
    pub words: Vec<LyricWord>,
    #[serde(default)]
    pub romanized: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LyricsResult {
    pub provider: LyricsProviderId,
    pub title: String,
    pub artist: String,
    pub synced: bool,
    pub inexact: bool,
    pub instrumental: bool,
    pub lines: Vec<LyricLine>,
    pub plain_text: Option<String>,
    #[serde(default)]
    pub romanized_plain_text: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AuthState {
    pub is_logged_in: bool,
    pub account_name: Option<String>,
    pub account_handle: Option<String>,
    pub avatar_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceLoginPrompt {
    pub user_code: String,
    pub verification_url: String,
    pub expires_in_secs: u32,
    pub poll_interval_secs: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PrivacyStats {
    pub telemetry_blocked: u64,
    pub params_stripped: u64,
    pub ads_pruned: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SponsorSkipEvent {
    pub category: String,
    pub from_secs: f64,
    pub to_secs: f64,
    pub uuid: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryData {
    pub liked_tracks: Vec<TrackItem>,
    pub playlists: Vec<ShelfItem>,
    pub history: Vec<TrackItem>,
    pub local_recent: Vec<TrackItem>,
    pub sync_notice: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeepLinkTarget {
    /// One of `"track"`, `"playlist"`, `"album"`, `"artist"`.
    pub kind: String,
    pub id: String,
}
