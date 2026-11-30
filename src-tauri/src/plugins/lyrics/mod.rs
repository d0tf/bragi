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
use serde::de::DeserializeOwned;
use std::collections::{HashMap, VecDeque};

pub(super) const MAX_LYRICS_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
const MAX_CACHED_LYRICS: usize = 64;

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

pub(super) async fn read_bounded_json_response<T: DeserializeOwned>(
    mut resp: reqwest::Response,
    max_bytes: usize,
) -> Option<T> {
    if !resp.status().is_success() {
        return None;
    }
    if resp
        .content_length()
        .is_some_and(|len| len > max_bytes as u64)
    {
        return None;
    }

    let mut body = Vec::new();
    while let Some(chunk) = resp.chunk().await.ok()? {
        if body.len().saturating_add(chunk.len()) > max_bytes {
            return None;
        }
        body.extend_from_slice(&chunk);
    }
    serde_json::from_slice::<T>(&body).ok()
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

    #[allow(clippy::too_many_arguments)]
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

        let order = resolve_provider_order(lyrics_cfg.preferred_provider, forced_provider);

        for provider in order {
            if let Some(cached) = self.lookup_cached_lyrics(video_id, provider, forced_provider) {
                return Some(cached);
            }

            let cache_key = (video_id.to_string(), provider);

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
                        http, rp, video_id, title, artist, dnt_cfg, dnt_guard,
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

        let disabled_cfg = SyncedLyricsConfig {
            enabled: false,
            preferred_provider: LyricsProviderId::Ytmusic,
            ..SyncedLyricsConfig::default()
        };
        assert!(
            service
                .get_lyrics(
                    &http,
                    &rp,
                    "vid_cached",
                    "Cached Track",
                    "Cached Artist",
                    None,
                    180,
                    None,
                    &disabled_cfg,
                    &dnt_cfg,
                    &dnt_guard,
                )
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
            .get_lyrics(
                &http,
                &rp,
                "vid_cached",
                "Cached Track",
                "Cached Artist",
                None,
                180,
                None,
                &enabled_cfg,
                &dnt_cfg,
                &dnt_guard,
            )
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

    #[tokio::test]
    async fn read_bounded_json_response_rejects_oversized_and_non_2xx_payloads() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback listener");
        let addr = listener.local_addr().expect("local addr");

        let server = tokio::spawn(async move {
            for _ in 0..3 {
                if let Ok((mut socket, _)) = listener.accept().await {
                    let mut req_buf = [0u8; 512];
                    let n = socket.read(&mut req_buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&req_buf[..n]);
                    let first_line = req.lines().next().unwrap_or("");

                    let resp = if first_line.contains("/ok") {
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 11\r\nConnection: close\r\n\r\n{\"ok\":true}".to_string()
                    } else if first_line.contains("/err") {
                        "HTTP/1.1 500 Internal Server Error\r\nContent-Type: application/json\r\nContent-Length: 12\r\nConnection: close\r\n\r\n{\"ok\":false}".to_string()
                    } else {
                        let big = format!("{{\"s\":\"{}\"}}", "x".repeat(120));
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{big}"
                        )
                    };
                    let _ = socket.write_all(resp.as_bytes()).await;
                }
            }
        });

        let client = Client::builder()
            .no_proxy()
            .build()
            .expect("build loopback test client");

        let ok_resp = client
            .get(format!("http://{addr}/ok"))
            .send()
            .await
            .expect("send /ok");
        let parsed: Option<serde_json::Value> = read_bounded_json_response(ok_resp, 64).await;
        assert_eq!(parsed.expect("valid json")["ok"], true);

        let err_resp = client
            .get(format!("http://{addr}/err"))
            .send()
            .await
            .expect("send /err");
        let parsed_err: Option<serde_json::Value> = read_bounded_json_response(err_resp, 64).await;
        assert!(parsed_err.is_none());

        let big_resp = client
            .get(format!("http://{addr}/big"))
            .send()
            .await
            .expect("send /big");
        let parsed_big: Option<serde_json::Value> = read_bounded_json_response(big_resp, 64).await;
        assert!(parsed_big.is_none());

        let _ = server.await;
    }
}
