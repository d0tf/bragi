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
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

#[derive(Debug, Default)]
pub struct PlaybackGeneration(AtomicU64);

impl PlaybackGeneration {
    pub fn new() -> Self {
        Self(AtomicU64::new(0))
    }

    pub fn next(&self) -> u64 {
        self.0.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub fn current(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }

    pub fn is_current(&self, generation: u64) -> bool {
        self.current() == generation
    }
}

pub struct AppState {
    pub config: Mutex<AppConfig>,
    pub app_data_dir: PathBuf,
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
    pub playback_generation: PlaybackGeneration,
}

impl AppState {
    pub fn next_playback_generation(&self) -> u64 {
        self.playback_generation.next()
    }

    pub fn current_playback_generation(&self) -> u64 {
        self.playback_generation.current()
    }

    pub fn is_playback_generation_current(&self, generation: u64) -> bool {
        self.playback_generation.is_current(generation)
    }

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
            let trimmed_cover = track.thumbnail_url.trim();
            let cover = if trimmed_cover.starts_with("https://")
                || trimmed_cover.starts_with("http://")
            {
                Some(trimmed_cover)
            } else {
                None
            };
            let dur = if track.duration_secs > 0 {
                Some(std::time::Duration::from_secs(track.duration_secs as u64))
            } else {
                None
            };
            let res = controls.set_metadata(souvlaki::MediaMetadata {
                title: Some(&track.title),
                artist: Some(&track.artist),
                album: track.album.as_deref(),
                cover_url: cover,
                duration: dur,
            });
            if let Err(err) = res {
                tracing::warn!("SMTC set_metadata failed (retrying without cover): {err}");
                if cover.is_some() {
                    if let Err(retry_err) = controls.set_metadata(souvlaki::MediaMetadata {
                        title: Some(&track.title),
                        artist: Some(&track.artist),
                        album: track.album.as_deref(),
                        cover_url: None,
                        duration: dur,
                    }) {
                        tracing::warn!("SMTC set_metadata retry failed: {retry_err}");
                    }
                }
            }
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
            if let Err(err) = controls.set_playback(playback) {
                tracing::warn!("SMTC set_playback failed: {err}");
            }
        }
    }

    pub fn update_smtc_stopped(&self) {
        if let Some(controls) = self.smtc.lock().as_mut() {
            if let Err(err) = controls.set_playback(souvlaki::MediaPlayback::Stopped) {
                tracing::warn!("SMTC set_playback(Stopped) failed: {err}");
            }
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

#[cfg(test)]
mod tests {
    use super::PlaybackGeneration;

    #[test]
    fn playback_generation_is_monotonic_and_invalidates_previous() {
        let tracker = PlaybackGeneration::new();
        assert_eq!(tracker.current(), 0);
        assert!(tracker.is_current(0));

        let first = tracker.next();
        assert_eq!(first, 1);
        assert_eq!(tracker.current(), first);
        assert!(tracker.is_current(first));
        assert!(!tracker.is_current(0));

        let second = tracker.next();
        assert!(second > first);
        assert_eq!(second, 2);
        assert!(tracker.is_current(second));
        assert!(!tracker.is_current(first));
    }
}
