use crate::config::{DoNotTrackConfig, LyricsProviderId};
use crate::models::{LyricLine, LyricsResult};
use crate::plugins::do_not_track::DoNotTrackGuard;
use reqwest::Client;
use rustypipe::client::RustyPipe;
use serde_json::{Value, json};

const YTM_NEXT_URL: &str = "https://music.youtube.com/youtubei/v1/next?prettyPrint=false";
const YTM_BROWSE_URL: &str = "https://music.youtube.com/youtubei/v1/browse?prettyPrint=false";

/// Native YouTube Music lyrics provider (directly calls InnerTube `next` -> `browse`
/// for both timed/synced lyrics and plain lyrics, with rustyPipe fallback — zero third-party proxy).
pub async fn fetch_ytmusic_lyrics(
    http: &Client,
    rp: &RustyPipe,
    video_id: &str,
    title: &str,
    artist: &str,
    dnt_cfg: &DoNotTrackConfig,
    dnt_guard: &DoNotTrackGuard,
) -> Option<LyricsResult> {
    // 1. Try direct Android Music InnerTube timed lyrics (supports cueRange timestamps)
    if let Some(res) =
        fetch_timed_innertube_lyrics(http, video_id, title, artist, dnt_cfg, dnt_guard).await
    {
        return Some(res);
    }

    // 2. Fallback to RustyPipe's built-in music_details + music_lyrics (plain lyrics)
    let details = rp.query().music_details(video_id).await.ok()?;
    let lyrics_id = details.lyrics_id?;
    let lyrics = rp.query().music_lyrics(lyrics_id).await.ok()?;
    let body = lyrics.body.trim();
    if body.is_empty() || body.eq_ignore_ascii_case("Lyrics not available") {
        return None;
    }

    Some(LyricsResult {
        provider: LyricsProviderId::Ytmusic,
        title: title.to_string(),
        artist: artist.to_string(),
        synced: false,
        inexact: false,
        instrumental: false,
        lines: Vec::new(),
        plain_text: Some(body.to_string()),
        romanized_plain_text: None,
    })
}

async fn fetch_timed_innertube_lyrics(
    http: &Client,
    video_id: &str,
    title: &str,
    artist: &str,
    dnt_cfg: &DoNotTrackConfig,
    dnt_guard: &DoNotTrackGuard,
) -> Option<LyricsResult> {
    let headers = dnt_guard.privacy_headers(dnt_cfg);

    let next_body = json!({
        "videoId": video_id,
        "context": {
            "client": {
                "clientName": "WEB_REMIX",
                "clientVersion": "1.20250401.01.00",
                "hl": "en",
                "gl": "US"
            }
        }
    });

    let next_json: Value = http
        .post(YTM_NEXT_URL)
        .headers(headers.clone())
        .json(&next_body)
        .send()
        .await
        .ok()?
        .json()
        .await
        .ok()?;

    let tabs = next_json
        .pointer("/contents/singleColumnMusicWatchNextResultsRenderer/tabbedRenderer/watchNextTabbedResultsRenderer/tabs")?
        .as_array()?;

    let browse_id = tabs.iter().find_map(|tab| {
        let page_type = tab
            .pointer("/tabRenderer/endpoint/browseEndpoint/browseEndpointContextSupportedConfigs/browseEndpointContextMusicConfig/pageType")
            .and_then(|v| v.as_str())?;
        if page_type == "MUSIC_PAGE_TYPE_TRACK_LYRICS" {
            tab.pointer("/tabRenderer/endpoint/browseEndpoint/browseId")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
        } else {
            None
        }
    })?;

    // Request browse with Android Music client to get timedLyricsData when available
    let browse_body = json!({
        "browseId": browse_id,
        "context": {
            "client": {
                "clientName": "ANDROID_MUSIC",
                "clientVersion": "7.21.50",
                "androidSdkVersion": 34,
                "hl": "en",
                "gl": "US"
            }
        }
    });

    let browse_json: Value = http
        .post(YTM_BROWSE_URL)
        .headers(headers)
        .json(&browse_body)
        .send()
        .await
        .ok()?
        .json()
        .await
        .ok()?;

    // Check timed lyrics path
    if let Some(timed_arr) = browse_json
        .pointer("/contents/elementRenderer/newElement/type/componentType/model/timedLyricsModel/lyricsData/timedLyricsData")
        .and_then(|v| v.as_array())
    {
        let mut lines: Vec<LyricLine> = Vec::new();
        for item in timed_arr {
            let raw_text = item
                .get("lyricLine")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let text = if raw_text == "♪" { "" } else { raw_text };
            if let (Some(start_ms), Some(end_ms)) = (
                item.pointer("/cueRange/startTimeMilliseconds")
                    .and_then(|v| v.as_str())
                    .and_then(|s| s.parse::<u64>().ok()),
                item.pointer("/cueRange/endTimeMilliseconds")
                    .and_then(|v| v.as_str())
                    .and_then(|s| s.parse::<u64>().ok()),
            ) {
                lines.push(LyricLine {
                    time_ms: start_ms,
                    duration_ms: end_ms.saturating_sub(start_ms),
                    text: text.to_string(),
                    words: Vec::new(),
                    romanized: None,
                });
            }
        }

        if !lines.is_empty() {
            return Some(LyricsResult {
                provider: LyricsProviderId::Ytmusic,
                title: title.to_string(),
                artist: artist.to_string(),
                synced: true,
                inexact: false,
                instrumental: false,
                lines,
                plain_text: None,
                romanized_plain_text: None,
            });
        }
    }

    // Check plain lyrics fallback path
    let plain = browse_json
        .pointer("/contents/sectionListRenderer/contents/0/musicDescriptionShelfRenderer/description/runs")
        .and_then(|v| v.as_array())
        .map(|runs| {
            runs.iter()
                .filter_map(|r| r.get("text").and_then(|t| t.as_str()))
                .collect::<String>()
        })
        .filter(|s| !s.trim().is_empty() && !s.trim().eq_ignore_ascii_case("Lyrics not available"));

    plain.map(|p| LyricsResult {
        provider: LyricsProviderId::Ytmusic,
        title: title.to_string(),
        artist: artist.to_string(),
        synced: false,
        inexact: false,
        instrumental: false,
        lines: Vec::new(),
        plain_text: Some(p),
        romanized_plain_text: None,
    })
}
