use crate::config::{DoNotTrackConfig, SponsorBlockConfig};
use crate::models::SponsorSegment;
use crate::plugins::do_not_track::DoNotTrackGuard;
use reqwest::Client;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct RawSkipSegment {
    segment: [f64; 2],
    #[serde(default)]
    category: String,
    #[serde(rename = "UUID", default)]
    uuid: String,
}

#[derive(Debug, Deserialize)]
struct HashPrefixVideoEntry {
    #[serde(rename = "videoID")]
    video_id: String,
    segments: Vec<RawSkipSegment>,
}

fn is_non_public_ipv4(ip: std::net::Ipv4Addr) -> bool {
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || ip.is_multicast()
}

pub fn validate_sponsorblock_url(raw: &str) -> Result<String, String> {
    let parsed =
        url::Url::parse(raw.trim()).map_err(|e| format!("Invalid SponsorBlock API URL: {e}"))?;
    if parsed.scheme() != "https" {
        return Err("SponsorBlock API URL must use https".into());
    }
    if matches!(parsed.host_str(), None | Some("")) {
        return Err("SponsorBlock API URL must include a host".into());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("SponsorBlock API URL must not contain credentials".into());
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err("SponsorBlock API URL must not include query or fragment".into());
    }
    match parsed.host() {
        Some(url::Host::Domain(domain)) => {
            let lower = domain.trim_end_matches('.').to_ascii_lowercase();
            if lower == "localhost" || lower.ends_with(".localhost") || lower.ends_with(".local") {
                return Err("SponsorBlock API URL must point to a public host".into());
            }
        }
        Some(url::Host::Ipv4(ip)) => {
            if is_non_public_ipv4(ip) {
                return Err("SponsorBlock API URL must point to a public host".into());
            }
        }
        Some(url::Host::Ipv6(ip)) => {
            let seg0 = ip.segments()[0];
            let is_unique_local = (seg0 & 0xfe00) == 0xfc00;
            let is_link_local = (seg0 & 0xffc0) == 0xfe80;
            let is_mapped_non_public = ip.to_ipv4_mapped().is_some_and(is_non_public_ipv4);
            if ip.is_loopback()
                || ip.is_unspecified()
                || ip.is_multicast()
                || is_unique_local
                || is_link_local
                || is_mapped_non_public
            {
                return Err("SponsorBlock API URL must point to a public host".into());
            }
        }
        None => {
            return Err("SponsorBlock API URL must include a host".into());
        }
    }
    Ok(parsed.as_str().trim_end_matches('/').to_string())
}

/// Fetch skip segments for `video_id` from SponsorBlock API.
/// When Do-Not-Track hash-prefix mode is enabled, uses `/api/skipSegments/{sha256_prefix}`
/// so the full video ID is never sent to SponsorBlock in plaintext.
pub async fn fetch_segments(
    http: &Client,
    video_id: &str,
    sb_cfg: &SponsorBlockConfig,
    dnt_cfg: &DoNotTrackConfig,
    dnt_guard: &DoNotTrackGuard,
) -> Vec<SponsorSegment> {
    if !sb_cfg.enabled || sb_cfg.categories.is_empty() || video_id.trim().is_empty() {
        return Vec::new();
    }

    let Ok(base) = validate_sponsorblock_url(&sb_cfg.api_url) else {
        return Vec::new();
    };
    let categories_json = serde_json::to_string(&sb_cfg.categories).unwrap_or_else(|_| "[]".into());
    let headers = dnt_guard.privacy_headers(dnt_cfg);

    let raw_segments: Vec<RawSkipSegment> =
        if dnt_cfg.enabled && dnt_cfg.use_sponsorblock_hash_prefix {
            let prefix = DoNotTrackGuard::sponsorblock_hash_prefix(video_id);
            let url = format!("{base}/api/skipSegments/{prefix}");
            match http
                .get(&url)
                .headers(headers)
                .query(&[("categories", categories_json.as_str())])
                .send()
                .await
            {
                Ok(resp) if resp.status().is_success() => {
                    match resp.json::<Vec<HashPrefixVideoEntry>>().await {
                        Ok(entries) => entries
                            .into_iter()
                            .find(|e| e.video_id == video_id)
                            .map(|e| e.segments)
                            .unwrap_or_default(),
                        Err(_) => Vec::new(),
                    }
                }
                _ => Vec::new(),
            }
        } else {
            let url = format!("{base}/api/skipSegments");
            match http
                .get(&url)
                .headers(headers)
                .query(&[
                    ("videoID", video_id),
                    ("categories", categories_json.as_str()),
                ])
                .send()
                .await
            {
                Ok(resp) if resp.status().is_success() => {
                    resp.json::<Vec<RawSkipSegment>>().await.unwrap_or_default()
                }
                _ => Vec::new(),
            }
        };

    let parsed: Vec<SponsorSegment> = raw_segments
        .into_iter()
        .filter(|s| s.segment[1] > s.segment[0])
        .map(|s| SponsorSegment {
            uuid: s.uuid,
            category: s.category,
            start: s.segment[0],
            end: s.segment[1],
        })
        .collect();

    sort_and_merge_segments(parsed)
}

/// Sort segments by start time and merge overlapping intervals (ported from pear-desktop's segments.ts).
pub fn sort_and_merge_segments(mut segments: Vec<SponsorSegment>) -> Vec<SponsorSegment> {
    segments.sort_by(|a, b| {
        a.start
            .partial_cmp(&b.start)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| {
                a.end
                    .partial_cmp(&b.end)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    });

    let mut compiled: Vec<SponsorSegment> = Vec::new();
    let mut current: Option<SponsorSegment> = None;

    for seg in segments {
        match &mut current {
            None => current = Some(seg),
            Some(cur) => {
                if cur.end < seg.start {
                    compiled.push(cur.clone());
                    *cur = seg;
                } else {
                    cur.end = cur.end.max(seg.end);
                }
            }
        }
    }

    if let Some(cur) = current {
        compiled.push(cur);
    }

    compiled
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(start: f64, end: f64) -> SponsorSegment {
        SponsorSegment {
            uuid: format!("{start}-{end}"),
            category: "music_offtopic".into(),
            start,
            end,
        }
    }

    #[test]
    fn merges_overlapping_and_sorts_segments() {
        let input = vec![
            seg(10.0, 20.0),
            seg(0.0, 5.0),
            seg(15.0, 25.0),
            seg(3.0, 6.0),
        ];
        let merged = sort_and_merge_segments(input);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].start, 0.0);
        assert_eq!(merged[0].end, 6.0);
        assert_eq!(merged[1].start, 10.0);
        assert_eq!(merged[1].end, 25.0);
    }

    #[test]
    fn handles_empty_and_contained_segments() {
        assert!(sort_and_merge_segments(vec![]).is_empty());
        let merged = sort_and_merge_segments(vec![seg(1.0, 10.0), seg(2.0, 5.0)]);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].start, 1.0);
        assert_eq!(merged[0].end, 10.0);
    }

    #[test]
    fn validate_sponsorblock_url_requires_https() {
        assert_eq!(
            validate_sponsorblock_url("https://sponsor.ajay.app").unwrap(),
            "https://sponsor.ajay.app"
        );
        assert_eq!(
            validate_sponsorblock_url("https://sponsor.ajay.app/").unwrap(),
            "https://sponsor.ajay.app"
        );

        assert!(validate_sponsorblock_url("http://sponsor.ajay.app").is_err());
        assert!(validate_sponsorblock_url("file:///etc/passwd").is_err());
        assert!(validate_sponsorblock_url("https://user:pass@example.com").is_err());
        assert!(validate_sponsorblock_url("").is_err());
    }

    #[test]
    fn rejects_query_fragment_and_private_hosts_in_sponsorblock_url() {
        assert_eq!(
            validate_sponsorblock_url("https://sponsor.ajay.app").unwrap(),
            "https://sponsor.ajay.app"
        );

        let rejected = [
            "https://sponsor.ajay.app?x=1",
            "https://sponsor.ajay.app#frag",
            "https://localhost:8443",
            "https://api.localhost",
            "https://nas.local",
            "https://127.0.0.1",
            "https://192.168.1.10",
            "https://10.0.0.1",
            "https://169.254.169.254",
            "https://[::1]",
            "https://[fe80::1]",
            "https://[fd00::1]",
            "https://[::ffff:127.0.0.1]",
        ];
        for raw in rejected {
            assert!(
                validate_sponsorblock_url(raw).is_err(),
                "expected rejected SponsorBlock URL: {raw}"
            );
        }
    }
}
