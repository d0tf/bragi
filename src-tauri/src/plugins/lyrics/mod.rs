pub mod lrc;
pub mod lrclib;
pub mod romanize;
pub mod ytmusic;

use crate::config::{DoNotTrackConfig, LyricsProviderId, SyncedLyricsConfig};
use crate::models::LyricsResult;
use crate::plugins::do_not_track::DoNotTrackGuard;
use parking_lot::Mutex;
use reqwest::Client;
use rustypipe::client::RustyPipe;
use std::collections::HashMap;

/// Strictly 2-provider synced lyrics orchestrator: LRClib & YouTube Music only.
pub struct LyricsService {
    cache: Mutex<HashMap<(String, LyricsProviderId), Option<LyricsResult>>>,
}

impl Default for LyricsService {
    fn default() -> Self {
        Self::new()
    }
}

impl LyricsService {
    pub fn new() -> Self {
        Self {
            cache: Mutex::new(HashMap::new()),
        }
    }

    pub async fn get_lyrics(
        &self,
        http: &Client,
        rp: &RustyPipe,
        video_id: &str,
        title: &str,
        artist: &str,
        album: Option<&str>,
        duration_secs: u32,
        forced_provider: Option<LyricsProviderId>,
        lyrics_cfg: &SyncedLyricsConfig,
        dnt_cfg: &DoNotTrackConfig,
        dnt_guard: &DoNotTrackGuard,
    ) -> Option<LyricsResult> {
        if !lyrics_cfg.enabled {
            return None;
        }

        let order = match forced_provider {
            Some(p) => vec![p],
            None => match lyrics_cfg.preferred_provider {
                LyricsProviderId::Lrclib => {
                    vec![LyricsProviderId::Lrclib, LyricsProviderId::Ytmusic]
                }
                LyricsProviderId::Ytmusic => {
                    vec![LyricsProviderId::Ytmusic, LyricsProviderId::Lrclib]
                }
            },
        };

        for provider in order {
            let cache_key = (video_id.to_string(), provider);
            if forced_provider.is_none() {
                if let Some(cached) = self.cache.lock().get(&cache_key).cloned() {
                    if cached.is_some() {
                        return cached;
                    }
                }
            }

            let fetched = match provider {
                LyricsProviderId::Lrclib => {
                    lrclib::fetch_lrclib_lyrics(
                        http,
                        title,
                        artist,
                        album,
                        duration_secs,
                        lyrics_cfg,
                        dnt_cfg,
                        dnt_guard,
                    )
                    .await
                }
                LyricsProviderId::Ytmusic => {
                    ytmusic::fetch_ytmusic_lyrics(
                        http,
                        rp,
                        video_id,
                        title,
                        artist,
                        dnt_cfg,
                        dnt_guard,
                    )
                    .await
                }
            };

            if let Some(mut res) = fetched {
                romanize::romanize_lyrics_result(http, &mut res, dnt_cfg, dnt_guard).await;
                self.cache.lock().insert(cache_key, Some(res.clone()));
                return Some(res);
            }
        }

        None
    }
}
