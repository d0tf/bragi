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
use std::collections::{HashMap, VecDeque};

pub(super) const MAX_LYRICS_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
const MAX_CACHED_LYRICS: usize = 64;

pub struct LyricsQuery<'a> {
    pub video_id: &'a str,
    pub title: &'a str,
    pub artist: &'a str,
    pub album: Option<&'a str>,
    pub duration_secs: u32,
    pub forced_provider: Option<LyricsProviderId>,
}

type LyricsCacheKey = (String, LyricsProviderId);

#[derive(Default)]
struct BoundedLyricsCache {
    entries: HashMap<LyricsCacheKey, Option<LyricsResult>>,
    order: VecDeque<LyricsCacheKey>,
}

impl BoundedLyricsCache {
    fn insert(&mut self, key: LyricsCacheKey, val: Option<LyricsResult>) {
        if !self.entries.contains_key(&key) {
            while self.entries.len() >= MAX_CACHED_LYRICS {
                if let Some(oldest) = self.order.pop_front() {
                    self.entries.remove(&oldest);
                } else {
                    break;
                }
            }
            self.order.push_back(key.clone());
        }
        self.entries.insert(key, val);
    }

    fn get(&self, key: &LyricsCacheKey) -> Option<&Option<LyricsResult>> {
        self.entries.get(key)
    }
}

/// Strictly 2-provider synced lyrics orchestrator: LRClib & YouTube Music only.
pub struct LyricsService {
    cache: Mutex<BoundedLyricsCache>,
}

impl Default for LyricsService {
    fn default() -> Self {
        Self::new()
    }
}

fn resolve_provider_order(
    preferred: LyricsProviderId,
    forced: Option<LyricsProviderId>,
) -> Vec<LyricsProviderId> {
    match forced {
        Some(p) => vec![p],
        None => match preferred {
            LyricsProviderId::Lrclib => vec![LyricsProviderId::Lrclib, LyricsProviderId::Ytmusic],
            LyricsProviderId::Ytmusic => vec![LyricsProviderId::Ytmusic, LyricsProviderId::Lrclib],
        },
    }
}

impl LyricsService {
    pub fn new() -> Self {
        Self {
            cache: Mutex::new(BoundedLyricsCache::default()),
        }
    }

    fn insert_cached(&self, key: LyricsCacheKey, val: Option<LyricsResult>) {
        self.cache.lock().insert(key, val);
    }

    fn lookup_cached_lyrics(
        &self,
        video_id: &str,
        provider: LyricsProviderId,
        forced_provider: Option<LyricsProviderId>,
    ) -> Option<LyricsResult> {
        if forced_provider.is_some() {
            return None;
        }
        let cache_key = (video_id.to_string(), provider);
        self.cache.lock().get(&cache_key).cloned().flatten()
    }

    pub async fn get_lyrics(
        &self,
        http: &Client,
        rp: &RustyPipe,
        query: &LyricsQuery<'_>,
        lyrics_cfg: &SyncedLyricsConfig,
        dnt_cfg: &DoNotTrackConfig,
        dnt_guard: &DoNotTrackGuard,
    ) -> Option<LyricsResult> {
        if !lyrics_cfg.enabled {
            return None;
        }

        let order = resolve_provider_order(lyrics_cfg.preferred_provider, query.forced_provider);

        for provider in order {
            if let Some(cached) =
                self.lookup_cached_lyrics(query.video_id, provider, query.forced_provider)
            {
                return Some(cached);
            }

            let cache_key = (query.video_id.to_string(), provider);

            let fetched = match provider {
                LyricsProviderId::Lrclib => {
                    lrclib::fetch_lrclib_lyrics(http, query, lyrics_cfg, dnt_cfg, dnt_guard).await
                }
                LyricsProviderId::Ytmusic => {
                    ytmusic::fetch_ytmusic_lyrics(
                        http,
                        rp,
                        query.video_id,
                        query.title,
                        query.artist,
                        dnt_cfg,
                        dnt_guard,
                    )
                    .await
                }
            };

            if let Some(mut res) = fetched {
                let res = match tokio::task::spawn_blocking(move || {
                    romanize::romanize_lyrics_result(&mut res);
                    res
                })
                .await
                {
                    Ok(romanized) => romanized,
                    Err(err) => {
                        tracing::warn!("Lyrics romanization task failed: {err}");
                        return None;
                    }
                };
                self.insert_cached(cache_key, Some(res.clone()));
                return Some(res);
            }
        }

        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::LyricLine;

    fn sample_lyrics(provider: LyricsProviderId, title: &str, artist: &str) -> LyricsResult {
        LyricsResult {
            provider,
            title: title.to_string(),
            artist: artist.to_string(),
            synced: true,
            inexact: false,
            instrumental: false,
            lines: vec![LyricLine {
                time_ms: 1_000,
                duration_ms: 2_000,
                text: "Hello world".to_string(),
                words: Vec::new(),
                romanized: None,
            }],
            plain_text: Some("Hello world".to_string()),
            romanized_plain_text: None,
        }
    }

    #[test]
    fn resolve_provider_order_respects_preference_and_forced_override() {
        assert_eq!(
            resolve_provider_order(LyricsProviderId::Lrclib, None),
            vec![LyricsProviderId::Lrclib, LyricsProviderId::Ytmusic]
        );
        assert_eq!(
            resolve_provider_order(LyricsProviderId::Ytmusic, None),
            vec![LyricsProviderId::Ytmusic, LyricsProviderId::Lrclib]
        );
        assert_eq!(
            resolve_provider_order(LyricsProviderId::Lrclib, Some(LyricsProviderId::Ytmusic)),
            vec![LyricsProviderId::Ytmusic]
        );
        assert_eq!(
            resolve_provider_order(LyricsProviderId::Ytmusic, Some(LyricsProviderId::Lrclib)),
            vec![LyricsProviderId::Lrclib]
        );
    }

    #[test]
    fn lookup_cached_lyrics_hits_positive_entry_ignores_none_and_bypasses_when_forced() {
        let service = LyricsService::new();
        let positive = sample_lyrics(LyricsProviderId::Lrclib, "Sample Song", "Sample Artist");

        {
            let mut cache = service.cache.lock();
            cache.insert(
                ("vid_ok".to_string(), LyricsProviderId::Lrclib),
                Some(positive),
            );
            cache.insert(("vid_miss".to_string(), LyricsProviderId::Lrclib), None);
        }

        let hit = service
            .lookup_cached_lyrics("vid_ok", LyricsProviderId::Lrclib, None)
            .expect("expected cached positive lyrics hit");
        assert_eq!(hit.provider, LyricsProviderId::Lrclib);
        assert_eq!(hit.title, "Sample Song");
        assert_eq!(hit.artist, "Sample Artist");

        assert!(
            service
                .lookup_cached_lyrics(
                    "vid_ok",
                    LyricsProviderId::Lrclib,
                    Some(LyricsProviderId::Lrclib),
                )
                .is_none(),
            "forced provider refresh must bypass cache"
        );

        assert!(
            service
                .lookup_cached_lyrics("vid_miss", LyricsProviderId::Lrclib, None)
                .is_none(),
            "negative None cache entry must never satisfy a cache hit"
        );
    }

    #[tokio::test]
    async fn get_lyrics_short_circuits_when_disabled_and_serves_cached_hit_without_network() {
        let service = LyricsService::new();
        let cached = sample_lyrics(LyricsProviderId::Ytmusic, "Cached Track", "Cached Artist");
        service.cache.lock().insert(
            ("vid_cached".to_string(), LyricsProviderId::Ytmusic),
            Some(cached),
        );

        let http = Client::builder()
            .no_proxy()
            .build()
            .expect("dummy reqwest client");
        let rp = RustyPipe::builder()
            .no_reporter()
            .build()
            .expect("dummy RustyPipe client");
        let dnt_cfg = DoNotTrackConfig::default();
        let dnt_guard = DoNotTrackGuard::new();

        let query = LyricsQuery {
            video_id: "vid_cached",
            title: "Cached Track",
            artist: "Cached Artist",
            album: None,
            duration_secs: 180,
            forced_provider: None,
        };

        let disabled_cfg = SyncedLyricsConfig {
            enabled: false,
            preferred_provider: LyricsProviderId::Ytmusic,
            ..SyncedLyricsConfig::default()
        };
        assert!(
            service
                .get_lyrics(&http, &rp, &query, &disabled_cfg, &dnt_cfg, &dnt_guard)
                .await
                .is_none(),
            "disabled lyrics config must short-circuit even with a cached entry"
        );

        let enabled_cfg = SyncedLyricsConfig {
            enabled: true,
            preferred_provider: LyricsProviderId::Ytmusic,
            ..SyncedLyricsConfig::default()
        };
        let result = service
            .get_lyrics(&http, &rp, &query, &enabled_cfg, &dnt_cfg, &dnt_guard)
            .await
            .expect("enabled lyrics config should return pre-seeded cache hit without network");
        assert_eq!(result.provider, LyricsProviderId::Ytmusic);
        assert_eq!(result.title, "Cached Track");
        assert_eq!(result.artist, "Cached Artist");
        assert_eq!(result.lines.len(), 1);
    }

    #[test]
    fn cache_evicts_oldest_entries_beyond_capacity() {
        let service = LyricsService::new();
        for i in 0..(MAX_CACHED_LYRICS + 5) {
            let vid = format!("vid_{i:03}");
            let lyrics = sample_lyrics(LyricsProviderId::Lrclib, &vid, "Artist");
            service.insert_cached((vid, LyricsProviderId::Lrclib), Some(lyrics));
        }

        assert_eq!(service.cache.lock().entries.len(), MAX_CACHED_LYRICS);
        for evicted in 0..5 {
            let vid = format!("vid_{evicted:03}");
            assert!(
                service
                    .lookup_cached_lyrics(&vid, LyricsProviderId::Lrclib, None)
                    .is_none(),
                "expected oldest entry {vid} to be evicted"
            );
        }
        let newest = format!("vid_{:03}", MAX_CACHED_LYRICS + 4);
        assert!(
            service
                .lookup_cached_lyrics(&newest, LyricsProviderId::Lrclib, None)
                .is_some(),
            "expected newest entry {newest} to stay cached"
        );
    }
}
