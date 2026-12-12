use crate::config::DoNotTrackConfig;
use crate::models::PrivacyStats;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicU64, Ordering};
use url::Url;

const TRACKING_PARAMS: &[&str] = &[
    "si",
    "pp",
    "feature",
    "fbclid",
    "gclid",
    "dclid",
    "utm_source",
    "utm_medium",
    "utm_campaign",
    "utm_term",
    "utm_content",
    "yclid",
    "mc_cid",
    "mc_eid",
];

const AD_JSON_KEYS: &[&str] = &[
    "playerAds",
    "adPlacements",
    "adSlots",
    "adBreakHeartbeatParams",
];

/// Privacy & Do-Not-Track guard built into Bragi's Rust HTTP/InnerTube pipeline.
pub struct DoNotTrackGuard {
    telemetry_blocked: AtomicU64,
    params_stripped: AtomicU64,
    ads_pruned: AtomicU64,
}

impl Default for DoNotTrackGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl DoNotTrackGuard {
    pub fn new() -> Self {
        Self {
            telemetry_blocked: AtomicU64::new(0),
            params_stripped: AtomicU64::new(0),
            ads_pruned: AtomicU64::new(0),
        }
    }

    pub fn record_telemetry_blocked(&self, count: u64) {
        self.telemetry_blocked.fetch_add(count, Ordering::Relaxed);
    }

    pub fn stats(&self) -> PrivacyStats {
        PrivacyStats {
            telemetry_blocked: self.telemetry_blocked.load(Ordering::Relaxed),
            params_stripped: self.params_stripped.load(Ordering::Relaxed),
            ads_pruned: self.ads_pruned.load(Ordering::Relaxed),
        }
    }

    /// Build privacy HTTP headers (`DNT: 1`, `Sec-GPC: 1`) when enabled.
    pub fn privacy_headers(&self, cfg: &DoNotTrackConfig) -> HeaderMap {
        let mut headers = HeaderMap::new();
        if cfg.enabled && cfg.send_dnt_headers {
            headers.insert(
                HeaderName::from_static("dnt"),
                HeaderValue::from_static("1"),
            );
            headers.insert(
                HeaderName::from_static("sec-gpc"),
                HeaderValue::from_static("1"),
            );
        }
        headers
    }

    /// Strip known tracking query parameters from any outbound/shared URL.
    pub fn sanitize_url(&self, raw: &str, cfg: &DoNotTrackConfig) -> String {
        if !cfg.enabled || !cfg.strip_tracking_params {
            return raw.to_string();
        }
        let Ok(mut parsed) = Url::parse(raw) else {
            return raw.to_string();
        };

        let mut stripped_count = 0u64;
        let kept: Vec<(String, String)> = parsed
            .query_pairs()
            .filter(|(k, _)| {
                let lower = k.to_ascii_lowercase();
                let is_tracker =
                    TRACKING_PARAMS.contains(&lower.as_str()) || lower.starts_with("utm_");
                if is_tracker {
                    stripped_count += 1;
                    false
                } else {
                    true
                }
            })
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();

        if stripped_count > 0 {
            self.params_stripped
                .fetch_add(stripped_count, Ordering::Relaxed);
            if kept.is_empty() {
                parsed.set_query(None);
            } else {
                let mut pairs = parsed.query_pairs_mut();
                pairs.clear();
                for (k, v) in kept {
                    pairs.append_pair(&k, &v);
                }
            }
        }
        parsed.to_string()
    }

    /// Recursively prune YouTube ad payload keys (`playerAds`, `adPlacements`, `adSlots`)
    /// from InnerTube JSON responses (native equivalent of pear-desktop's InPlayer pruner).
    pub fn prune_ad_fields(&self, value: &mut Value, cfg: &DoNotTrackConfig) {
        if !cfg.enabled {
            return;
        }
        let removed = prune_recursive(value);
        if removed > 0 {
            self.ads_pruned.fetch_add(removed, Ordering::Relaxed);
        }
    }

    /// Compute 4-hex-char SHA-256 hash prefix for SponsorBlock's k-anonymity endpoint.
    pub fn sponsorblock_hash_prefix(video_id: &str) -> String {
        let mut hasher = Sha256::new();
        hasher.update(video_id.as_bytes());
        let digest = hasher.finalize();
        let full_hex = hex::encode(digest);
        full_hex[..4].to_string()
    }
}

fn prune_recursive(value: &mut Value) -> u64 {
    let mut count = 0;
    match value {
        Value::Object(map) => {
            for &key in AD_JSON_KEYS {
                if map.remove(key).is_some() {
                    count += 1;
                }
            }
            for child in map.values_mut() {
                count += prune_recursive(child);
            }
        }
        Value::Array(arr) => {
            for item in arr.iter_mut() {
                count += prune_recursive(item);
            }
        }
        _ => {}
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn strips_youtube_tracking_params_preserving_video_id() {
        let guard = DoNotTrackGuard::new();
        let cfg = DoNotTrackConfig::default();
        let cleaned = guard.sanitize_url(
            "https://music.youtube.com/watch?v=dQw4w9WgXcQ&si=abc123&pp=ygU&utm_source=share",
            &cfg,
        );
        assert_eq!(cleaned, "https://music.youtube.com/watch?v=dQw4w9WgXcQ");
        assert_eq!(guard.stats().params_stripped, 3);
    }

    #[test]
    fn prunes_ad_fields_recursively() {
        let guard = DoNotTrackGuard::new();
        let cfg = DoNotTrackConfig::default();
        let mut payload = json!({
            "videoDetails": { "videoId": "abc" },
            "playerAds": [1, 2],
            "playerResponse": {
                "adPlacements": [{ "id": 1 }],
                "adSlots": [{ "id": 2 }]
            }
        });
        guard.prune_ad_fields(&mut payload, &cfg);
        assert!(payload.get("playerAds").is_none());
        assert!(payload["playerResponse"].get("adPlacements").is_none());
        assert!(payload["playerResponse"].get("adSlots").is_none());
        assert_eq!(guard.stats().ads_pruned, 3);
    }

    #[test]
    fn hash_prefix_is_four_lowercase_hex_chars() {
        let prefix = DoNotTrackGuard::sponsorblock_hash_prefix("dQw4w9WgXcQ");
        assert_eq!(prefix.len(), 4);
        assert!(prefix.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn privacy_headers_respect_enabled_and_send_dnt_flags() {
        let guard = DoNotTrackGuard::new();

        let enabled_cfg = DoNotTrackConfig {
            enabled: true,
            send_dnt_headers: true,
            ..Default::default()
        };
        let headers = guard.privacy_headers(&enabled_cfg);
        assert_eq!(headers.get("dnt").and_then(|v| v.to_str().ok()), Some("1"));
        assert_eq!(
            headers.get("sec-gpc").and_then(|v| v.to_str().ok()),
            Some("1")
        );

        let disabled_dnt = DoNotTrackConfig {
            enabled: true,
            send_dnt_headers: false,
            ..Default::default()
        };
        assert!(guard.privacy_headers(&disabled_dnt).is_empty());

        let globally_disabled = DoNotTrackConfig {
            enabled: false,
            send_dnt_headers: true,
            ..Default::default()
        };
        assert!(guard.privacy_headers(&globally_disabled).is_empty());
    }

    #[test]
    fn sanitize_url_clears_query_when_only_tracking_params_present_and_respects_flags() {
        let guard = DoNotTrackGuard::new();
        let cfg = DoNotTrackConfig::default();

        // When all params are trackers, set_query(None) removes the trailing '?' cleanly.
        let cleaned = guard.sanitize_url(
            "https://music.youtube.com/watch?si=abc&fbclid=xyz&utm_custom=1",
            &cfg,
        );
        assert_eq!(cleaned, "https://music.youtube.com/watch");
        assert_eq!(guard.stats().params_stripped, 3);

        // Disabled strip_tracking_params or disabled DNT leaves URL untouched.
        let raw = "https://music.youtube.com/watch?v=dQw4w9WgXcQ&si=keep";
        let no_strip = DoNotTrackConfig {
            enabled: true,
            strip_tracking_params: false,
            ..Default::default()
        };
        assert_eq!(guard.sanitize_url(raw, &no_strip), raw);
        let disabled = DoNotTrackConfig {
            enabled: false,
            strip_tracking_params: true,
            ..Default::default()
        };
        assert_eq!(guard.sanitize_url(raw, &disabled), raw);
        assert_eq!(guard.stats().params_stripped, 3);
    }

    #[test]
    fn prunes_ad_fields_inside_nested_arrays_and_respects_disabled_flag() {
        let guard = DoNotTrackGuard::new();
        let mut payload = json!({
            "items": [
                {
                    "playerAds": [1],
                    "nested": [
                        {
                            "adBreakHeartbeatParams": "secret",
                            "keep": true
                        }
                    ]
                },
                [
                    {
                        "adSlots": [{ "id": 9 }],
                        "adPlacements": []
                    }
                ]
            ]
        });

        let disabled = DoNotTrackConfig {
            enabled: false,
            ..Default::default()
        };
        guard.prune_ad_fields(&mut payload, &disabled);
        assert_eq!(guard.stats().ads_pruned, 0);
        assert!(payload["items"][0].get("playerAds").is_some());

        let enabled = DoNotTrackConfig::default();
        guard.prune_ad_fields(&mut payload, &enabled);
        assert!(payload["items"][0].get("playerAds").is_none());
        assert!(
            payload["items"][0]["nested"][0]
                .get("adBreakHeartbeatParams")
                .is_none()
        );
        assert_eq!(payload["items"][0]["nested"][0]["keep"], json!(true));
        assert!(payload["items"][1][0].get("adSlots").is_none());
        assert!(payload["items"][1][0].get("adPlacements").is_none());
        assert_eq!(guard.stats().ads_pruned, 4);
    }
}
