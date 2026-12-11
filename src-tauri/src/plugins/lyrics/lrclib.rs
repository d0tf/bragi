use crate::config::{DoNotTrackConfig, LyricsProviderId, SyncedLyricsConfig};
use crate::models::LyricsResult;
use crate::plugins::do_not_track::DoNotTrackGuard;
use crate::plugins::lyrics::lrc::parse_lrc;
use reqwest::Client;
use serde::Deserialize;
use strsim::jaro_winkler;

const LRCLIB_BASE: &str = "https://lrclib.net";
const LRCLIB_UA: &str = concat!(
    "Bragi/",
    env!("CARGO_PKG_VERSION"),
    " (https://github.com/d0tf/bragi)"
);

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LrcLibItem {
    track_name: String,
    artist_name: String,
    #[serde(default)]
    duration: Option<f64>,
    #[serde(default)]
    instrumental: bool,
    plain_lyrics: Option<String>,
    synced_lyrics: Option<String>,
}

/// Strip YouTube Music UI prefixes ("Song • ", "Video • ") and trailing view/play counts from artist strings.
pub fn clean_lyrics_artist(raw: &str) -> String {
    let mut parts: Vec<&str> = raw
        .split(['•', '·'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();

    while let Some(&first) = parts.first() {
        let lower = first.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "song" | "video" | "single" | "album" | "ep" | "episode" | "podcast" | "track"
        ) {
            parts.remove(0);
        } else {
            break;
        }
    }

    parts.retain(|p| {
        let lower = p.to_ascii_lowercase();
        !lower.ends_with(" plays")
            && !lower.ends_with(" views")
            && !lower.ends_with(" monthly listeners")
            && !(p.contains(':') && p.chars().all(|c| c.is_ascii_digit() || c == ':'))
    });

    let candidate = parts
        .first()
        .copied()
        .unwrap_or(raw)
        .trim()
        .trim_end_matches(" - Topic")
        .trim();
    candidate.to_string()
}

/// Strip featuring/video/audio noise tags such as `(feat. ...)`, `[Official Video]`, `(Lyrics)` from track titles.
pub fn clean_lyrics_title(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut i = 0;
    let bytes = raw.as_bytes();
    while i < bytes.len() {
        let ch = bytes[i] as char;
        if ch == '(' || ch == '[' {
            let close = if ch == '(' { ')' } else { ']' };
            if let Some(end_rel) = raw[i + 1..].find(close) {
                let inner = raw[i + 1..i + 1 + end_rel].trim().to_ascii_lowercase();
                let is_noise = inner.starts_with("feat")
                    || inner.starts_with("ft.")
                    || inner.starts_with("ft ")
                    || inner.starts_with("with ")
                    || inner.contains("official")
                    || inner.contains("lyric")
                    || inner.contains("audio")
                    || inner.contains("music video")
                    || inner.contains("visualizer")
                    || inner.contains("explicit")
                    || inner.contains("remaster")
                    || inner.contains("unreleased")
                    || inner.contains("hq")
                    || inner.contains("hd");
                if is_noise {
                    i += 1 + end_rel + 1;
                    continue;
                }
            }
        }
        let Some(next_char) = raw[i..].chars().next() else {
            break;
        };
        out.push(next_char);
        i += next_char.len_utf8();
    }

    // Collapse duplicate spaces and strip trailing dash separators
    let collapsed = out.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed
        .trim_end_matches(['-', '–', '—', '|'])
        .trim()
        .to_string()
}

#[allow(clippy::too_many_arguments)]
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
    let cleaned_artist = clean_lyrics_artist(artist);
    let cleaned_title = clean_lyrics_title(title);
    let query_artist = if cleaned_artist.is_empty() {
        artist.trim()
    } else {
        cleaned_artist.as_str()
    };
    let query_title = if cleaned_title.is_empty() {
        title.trim()
    } else {
        cleaned_title.as_str()
    };

    // 1. Fast exact path: GET /api/get (cleaned artist & title)
    if duration_secs > 0 && !query_artist.is_empty() && !query_title.is_empty() {
        let mut req = http
            .get(format!("{LRCLIB_BASE}/api/get"))
            .headers(headers.clone())
            .header("User-Agent", LRCLIB_UA)
            .query(&[
                ("artist_name", query_artist),
                ("track_name", query_title),
                ("duration", &duration_secs.to_string()),
            ]);
        if let Some(alb) = album.filter(|a| !a.trim().is_empty()) {
            req = req.query(&[("album_name", alb)]);
        }

        if let Ok(resp) = req.send().await {
            if let Some(item) = super::read_bounded_json_response::<LrcLibItem>(
                resp,
                super::MAX_LYRICS_RESPONSE_BYTES,
            )
            .await
            {
                if let Some(res) = convert_item(item, duration_secs, false) {
                    return Some(res);
                }
            }
        }
    }

    // 2. Structured search: artist_name + cleaned track_name (no album filter so singles/compilations match!)
    let mut items = if !query_artist.is_empty() && !query_title.is_empty() {
        search_lrclib(
            http,
            &headers,
            &[("artist_name", query_artist), ("track_name", query_title)],
        )
        .await
    } else {
        Vec::new()
    };
    let mut inexact = false;

    // 3. Fallback: free-text query "<clean_title> <clean_artist>"
    if items.is_empty() && lyrics_cfg.show_inexact {
        inexact = true;
        let q = format!("{query_title} {query_artist}");
        items = search_lrclib(http, &headers, &[("q", q.trim())]).await;

        // 4. Last-resort fallback: title only (still artist-filtered via select_best_match!)
        if items.is_empty() && !query_title.is_empty() {
            items = search_lrclib(http, &headers, &[("q", query_title)]).await;
        }
    }

    select_best_match(items, query_artist, duration_secs)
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
        .header("User-Agent", LRCLIB_UA)
        .query(params)
        .send()
        .await
    {
        Ok(resp) => super::read_bounded_json_response::<Vec<LrcLibItem>>(
            resp,
            super::MAX_LYRICS_RESPONSE_BYTES,
        )
        .await
        .unwrap_or_default(),
        Err(_) => Vec::new(),
    }
}

fn split_artists(s: &str) -> Vec<String> {
    s.replace(" feat. ", ",")
        .replace(" ft. ", ",")
        .replace(" x ", ",")
        .replace(" X ", ",")
        .split(['&', ',', ';', '/'])
        .map(|part| part.trim().to_lowercase())
        .filter(|part| !part.is_empty())
        .collect()
}

fn select_best_match(
    items: Vec<LrcLibItem>,
    target_artist: &str,
    duration_secs: u32,
) -> Option<LrcLibItem> {
    let target_artists = split_artists(target_artist);

    let mut filtered: Vec<LrcLibItem> = items
        .into_iter()
        .filter(|item| {
            let has_text = item.instrumental
                || item
                    .synced_lyrics
                    .as_deref()
                    .map(|s| !s.trim().is_empty())
                    .unwrap_or(false)
                || item
                    .plain_lyrics
                    .as_deref()
                    .map(|s| !s.trim().is_empty())
                    .unwrap_or(false);
            if !has_text {
                return false;
            }
            if target_artists.is_empty() {
                return true;
            }
            let item_artists = split_artists(&item.artist_name);
            let mut best_ratio = 0.0_f64;
            for a in &target_artists {
                for b in &item_artists {
                    if a == b
                        || (a.len() >= 3 && (b.contains(a.as_str()) || a.contains(b.as_str())))
                    {
                        return true;
                    }
                    best_ratio = best_ratio.max(jaro_winkler(a, b));
                }
            }
            best_ratio >= 0.80
        })
        .collect();

    let dur = duration_secs as f64;
    filtered.sort_by(|a, b| {
        let a_synced = a
            .synced_lyrics
            .as_deref()
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false);
        let b_synced = b
            .synced_lyrics
            .as_deref()
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false);
        b_synced.cmp(&a_synced).then_with(|| {
            if duration_secs > 0 {
                let da = (a.duration.unwrap_or(dur) - dur).abs();
                let db = (b.duration.unwrap_or(dur) - dur).abs();
                da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
            } else {
                std::cmp::Ordering::Equal
            }
        })
    });

    let best = filtered.into_iter().next()?;
    if duration_secs > 0 {
        if let Some(item_dur) = best.duration {
            if item_dur > 0.0 && (item_dur - dur).abs() > 20.0 {
                return None;
            }
        }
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
            romanized_plain_text: None,
        });
    }

    let synced_raw = item.synced_lyrics.filter(|s| !s.trim().is_empty());
    let plain_raw = item.plain_lyrics.filter(|s| !s.trim().is_empty());

    if synced_raw.is_none() && plain_raw.is_none() {
        return None;
    }

    let item_dur = item.duration.unwrap_or(0.0);
    let song_ms = if duration_secs > 0 {
        Some(duration_secs as u64 * 1000)
    } else if item_dur > 0.0 {
        Some((item_dur * 1000.0) as u64)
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
        romanized_plain_text: None,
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
                duration: Some(200.0),
                instrumental: false,
                plain_lyrics: Some("nope".into()),
                synced_lyrics: Some("[00:01.00]nope".into()),
            },
            LrcLibItem {
                track_name: "Track".into(),
                artist_name: "Wardruna".into(),
                duration: Some(202.0),
                instrumental: false,
                plain_lyrics: Some("plain".into()),
                synced_lyrics: Some("[00:05.00]Synced line".into()),
            },
        ];
        let matched = select_best_match(items, "Wardruna", 200).expect("should match Wardruna");
        assert_eq!(matched.artist_name, "Wardruna");
    }

    #[test]
    fn cleans_ytm_artist_prefixes_and_feat_title_tags() {
        assert_eq!(clean_lyrics_artist("Song • Joji"), "Joji");
        assert_eq!(
            clean_lyrics_artist("Song • Don Toliver, CHASE B & SoFaygo • 12M plays"),
            "Don Toliver, CHASE B & SoFaygo"
        );
        assert_eq!(clean_lyrics_artist("Jiandro - Topic"), "Jiandro");

        assert_eq!(
            clean_lyrics_title("Confess Your Love (feat. ola.wav)"),
            "Confess Your Love"
        );
        assert_eq!(
            clean_lyrics_title("Cooler Than Cooler (Official Video) [HQ]"),
            "Cooler Than Cooler"
        );
        assert_eq!(
            clean_lyrics_title("Exit Music (For A Film)"),
            "Exit Music (For A Film)"
        );
    }

    #[test]
    fn cleans_multibyte_utf8_titles_with_noise_tags_without_panicking() {
        assert_eq!(
            clean_lyrics_title("夜に駆ける (Official Music Video) —"),
            "夜に駆ける"
        );
        assert_eq!(
            clean_lyrics_title("夜に駆ける [Remastered 2024]"),
            "夜に駆ける"
        );
        assert_eq!(clean_lyrics_title("봄날 [feat. Artist] (HD)"), "봄날");
        assert_eq!(clean_lyrics_title("🎵 Runaway (Lyrics)"), "🎵 Runaway");
    }

    #[test]
    fn deserializes_lrclib_item_with_null_duration() {
        let raw = r#"[{"trackName":"Confess Your Love","artistName":"Jiandro","duration":null,"instrumental":false,"plainLyrics":"Run to me","syncedLyrics":"[00:02.00]Run to me"}]"#;
        let items: Vec<LrcLibItem> = serde_json::from_str(raw).expect("parse null duration");
        let matched = select_best_match(items, "Jiandro", 132).expect("match");
        assert_eq!(matched.track_name, "Confess Your Love");
    }
}
