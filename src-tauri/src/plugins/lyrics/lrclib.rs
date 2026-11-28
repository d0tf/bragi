use crate::config::{DoNotTrackConfig, LyricsProviderId, SyncedLyricsConfig};
use crate::models::LyricsResult;
use crate::plugins::do_not_track::DoNotTrackGuard;
use crate::plugins::lyrics::lrc::parse_lrc;
use reqwest::Client;
use serde::Deserialize;
use strsim::jaro_winkler;

const LRCLIB_BASE: &str = "https://lrclib.net";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LrcLibItem {
    track_name: String,
    artist_name: String,
    #[serde(default)]
    duration: f64,
    #[serde(default)]
    instrumental: bool,
    plain_lyrics: Option<String>,
    synced_lyrics: Option<String>,
}

pub async fn fetch_lrclib_lyrics(
    http: &Client,
    title: &str,
    artist: &str,
    album: Option<&str>,
    duration_secs: u32,
    lyrics_cfg: &SyncedLyricsConfig,
    dnt_cfg: &DoNotTrackConfig,
    dnt_guard: &DoNotTrackGuard,
) -> Option<LyricsResult> {
    let headers = dnt_guard.privacy_headers(dnt_cfg);

    // 1. Fast exact path: GET /api/get
    if duration_secs > 0 {
        let mut req = http
            .get(format!("{LRCLIB_BASE}/api/get"))
            .headers(headers.clone())
            .header("User-Agent", "Bragi Desktop/0.1.0")
            .query(&[
                ("artist_name", artist),
                ("track_name", title),
                ("duration", &duration_secs.to_string()),
            ]);
        if let Some(alb) = album.filter(|a| !a.trim().is_empty()) {
            req = req.query(&[("album_name", alb)]);
        }

        if let Ok(resp) = req.send().await {
            if resp.status().is_success() {
                if let Ok(item) = resp.json::<LrcLibItem>().await {
                    if let Some(res) = convert_item(item, duration_secs, false) {
                        return Some(res);
                    }
                }
            }
        }
    }

    // 2. Search fallback path (ported from pear-desktop's LRCLib.ts with Jaro-Winkler artist matching)
    let mut query_params: Vec<(&str, &str)> = vec![("artist_name", artist), ("track_name", title)];
    if let Some(alb) = album.filter(|a| !a.trim().is_empty()) {
        query_params.push(("album_name", alb));
    }

    let mut items = search_lrclib(http, &headers, &query_params).await;
    let mut inexact = false;

    if items.is_empty() && lyrics_cfg.show_inexact {
        inexact = true;
        let q = format!("{title} {artist}");
        items = search_lrclib(http, &headers, &[("q", q.as_str())]).await;
        if items.is_empty() {
            items = search_lrclib(http, &headers, &[("q", title)]).await;
        }
    }

    select_best_match(items, artist, duration_secs)
        .and_then(|item| convert_item(item, duration_secs, inexact))
}

async fn search_lrclib(
    http: &Client,
    headers: &reqwest::header::HeaderMap,
    params: &[(&str, &str)],
) -> Vec<LrcLibItem> {
    match http
        .get(format!("{LRCLIB_BASE}/api/search"))
        .headers(headers.clone())
        .header("User-Agent", "Bragi Desktop/0.1.0")
        .query(params)
        .send()
        .await
    {
        Ok(resp) if resp.status().is_success() => {
            resp.json::<Vec<LrcLibItem>>().await.unwrap_or_default()
        }
        _ => Vec::new(),
    }
}

fn select_best_match(items: Vec<LrcLibItem>, target_artist: &str, duration_secs: u32) -> Option<LrcLibItem> {
    let target_artists: Vec<String> = target_artist
        .split(|c| c == '&' || c == ',')
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();

    let mut filtered: Vec<LrcLibItem> = items
        .into_iter()
        .filter(|item| {
            let item_artists: Vec<String> = item
                .artist_name
                .split(|c| c == '&' || c == ',')
                .map(|s| s.trim().to_lowercase())
                .filter(|s| !s.is_empty())
                .collect();

            let mut best_ratio = 0.0_f64;
            for a in &target_artists {
                for b in &item_artists {
                    best_ratio = best_ratio.max(jaro_winkler(a, b));
                }
            }
            best_ratio > 0.88
        })
        .collect();

    let dur = duration_secs as f64;
    filtered.sort_by(|a, b| {
        // Prefer synced lyrics over plain-only, then closest duration
        let a_synced = a.synced_lyrics.as_deref().map(|s| !s.trim().is_empty()).unwrap_or(false);
        let b_synced = b.synced_lyrics.as_deref().map(|s| !s.trim().is_empty()).unwrap_or(false);
        b_synced.cmp(&a_synced).then_with(|| {
            (a.duration - dur)
                .abs()
                .partial_cmp(&(b.duration - dur).abs())
                .unwrap_or(std::cmp::Ordering::Equal)
        })
    });

    let best = filtered.into_iter().next()?;
    if duration_secs > 0 && (best.duration - dur).abs() > 15.0 {
        return None;
    }
    Some(best)
}

fn convert_item(item: LrcLibItem, duration_secs: u32, inexact: bool) -> Option<LyricsResult> {
    if item.instrumental {
        return Some(LyricsResult {
            provider: LyricsProviderId::Lrclib,
            title: item.track_name,
            artist: item.artist_name,
            synced: false,
            inexact,
            instrumental: true,
            lines: Vec::new(),
            plain_text: None,
        });
    }

    let synced_raw = item.synced_lyrics.filter(|s| !s.trim().is_empty());
    let plain_raw = item.plain_lyrics.filter(|s| !s.trim().is_empty());

    if synced_raw.is_none() && plain_raw.is_none() {
        return None;
    }

    let song_ms = if duration_secs > 0 {
        Some(duration_secs as u64 * 1000)
    } else if item.duration > 0.0 {
        Some((item.duration * 1000.0) as u64)
    } else {
        None
    };

    let lines = synced_raw
        .as_deref()
        .map(|raw| parse_lrc(raw, song_ms))
        .unwrap_or_default();

    Some(LyricsResult {
        provider: LyricsProviderId::Lrclib,
        title: item.track_name,
        artist: item.artist_name,
        synced: !lines.is_empty(),
        inexact,
        instrumental: false,
        lines,
        plain_text: plain_raw,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_closest_synced_artist_within_duration() {
        let items = vec![
            LrcLibItem {
                track_name: "Track".into(),
                artist_name: "Wrong Artist".into(),
                duration: 200.0,
                instrumental: false,
                plain_lyrics: Some("nope".into()),
                synced_lyrics: Some("[00:01.00]nope".into()),
            },
            LrcLibItem {
                track_name: "Track".into(),
                artist_name: "Wardruna".into(),
                duration: 202.0,
                instrumental: false,
                plain_lyrics: Some("plain".into()),
                synced_lyrics: Some("[00:05.00]Synced line".into()),
            },
        ];
        let matched = select_best_match(items, "Wardruna", 200).expect("should match Wardruna");
        assert_eq!(matched.artist_name, "Wardruna");
    }
}
