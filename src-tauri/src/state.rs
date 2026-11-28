use crate::audio::engine::{AudioCommand, AudioEngineHandle};
use crate::auth::AuthManager;
use crate::config::AppConfig;
use crate::models::{PlayerStateSnapshot, ResolvedAudioStream, TrackItem};
use crate::plugins::discord::DiscordHandle;
use crate::plugins::do_not_track::DoNotTrackGuard;
use crate::plugins::lyrics::LyricsService;
use parking_lot::Mutex;
use reqwest::Client;
use rustypipe::client::RustyPipe;
use std::path::PathBuf;
use std::sync::Arc;

pub struct AppState {
    pub config: Mutex<AppConfig>,
    pub config_path: PathBuf,
    pub recent_path: PathBuf,
    pub http: Client,
    pub rustypipe: RustyPipe,
    pub auth: AuthManager,
    pub audio: AudioEngineHandle,
    pub lyrics: LyricsService,
    pub discord: DiscordHandle,
    pub dnt: DoNotTrackGuard,
    pub player_state: Mutex<PlayerStateSnapshot>,
    pub current_streams: Mutex<Vec<ResolvedAudioStream>>,
    pub local_recent: Mutex<Vec<TrackItem>>,
    pub smtc: Mutex<Option<souvlaki::MediaControls>>,
}

impl AppState {
    pub fn persist_config(&self) {
        let cfg = self.config.lock().clone();
        if let Err(e) = cfg.save_to_file(&self.config_path) {
            tracing::warn!("Failed to persist config: {e}");
        }
    }

    pub fn push_recent(&self, track: TrackItem) {
        let mut recent = self.local_recent.lock();
        recent.retain(|t| t.video_id != track.video_id);
        recent.insert(0, track);
        recent.truncate(30);
        if let Ok(json) = serde_json::to_string_pretty(&*recent) {
            if let Some(parent) = self.recent_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(&self.recent_path, json);
        }
    }

    pub fn update_smtc_metadata(&self, track: &TrackItem) {
        if let Some(controls) = self.smtc.lock().as_mut() {
            let cover = if track.thumbnail_url.is_empty() {
                None
            } else {
                Some(track.thumbnail_url.as_str())
            };
            let dur = if track.duration_secs > 0 {
                Some(std::time::Duration::from_secs(track.duration_secs as u64))
            } else {
                None
            };
            let _ = controls.set_metadata(souvlaki::MediaMetadata {
                title: Some(&track.title),
                artist: Some(&track.artist),
                album: track.album.as_deref(),
                cover_url: cover,
                duration: dur,
            });
        }
    }

    pub fn update_smtc_playback(&self, is_playing: bool, position_secs: f64) {
        if let Some(controls) = self.smtc.lock().as_mut() {
            let pos = Some(souvlaki::MediaPosition(std::time::Duration::from_secs_f64(
                position_secs.max(0.0),
            )));
            let playback = if is_playing {
                souvlaki::MediaPlayback::Playing { progress: pos }
            } else {
                souvlaki::MediaPlayback::Paused { progress: pos }
            };
            let _ = controls.set_playback(playback);
        }
    }

    pub fn apply_volume(&self, volume_percent: f32, muted: bool) {
        let clamped = (volume_percent.clamp(0.0, 100.0) * 10.0).round() / 10.0;
        let exp = {
            let mut cfg = self.config.lock();
            cfg.precise_volume.saved_volume = clamped;
            cfg.precise_volume.exponential_curve
        };
        {
            let mut ps = self.player_state.lock();
            ps.volume_percent = clamped;
            ps.is_muted = muted;
        }
        self.audio.send(AudioCommand::SetVolume {
            volume_percent: clamped,
            exponential: exp,
            muted,
        });
    }
}

pub type SharedAppState = Arc<AppState>;
