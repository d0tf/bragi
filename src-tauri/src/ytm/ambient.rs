use crate::auth::YTM_WEB_CLIENT_VERSION;
use crate::models::ResolvedVideoStream;
use reqwest::Client;
use reqwest::header::{RANGE, USER_AGENT};
use rustypipe::client::RustyPipe;
use serde_json::{Value, json};
use std::time::Duration;
use tokio::time::timeout;

use super::parsers::{clean_ytm_track_subtitle, normalize_track_key};
use super::resolver::{InnertubePlayerClient, get_or_fetch_visitor_data};
use super::{
    MAX_INNERTUBE_JSON_BYTES, YT_PLAYER_GAPIS_URL, YTM_NEXT_URL, is_valid_https_stream_url,
    is_valid_youtube_id, read_bounded_json_value,
};

/// Extract lightweight H.264 (`avc1`) MP4 video-only streams (preferring 480p–720p)
/// for Apple Music-style muted ambient video backdrops in WebView2.
pub fn parse_innertube_player_video_streams(
    val: &Value,
    user_agent: Option<&str>,
    is_music_video: bool,
) -> Vec<ResolvedVideoStream> {
    let Some(formats) = val
        .pointer("/streamingData/adaptiveFormats")
        .and_then(|v| v.as_array())
    else {
        return Vec::new();
    };

    let video_len_secs = val
        .pointer("/videoDetails/lengthSeconds")
        .and_then(|v| {
            v.as_str()
                .and_then(|s| s.parse::<f64>().ok())
                .or_else(|| v.as_f64())
        })
        .unwrap_or(0.0);

    let mut scored: Vec<((u32, u64), ResolvedVideoStream)> = Vec::new();
    for f in formats {
        let Some(url) = f
            .get("url")
            .and_then(|v| v.as_str())
            .filter(|u| is_valid_https_stream_url(u))
        else {
            continue;
        };
        let Some(mime) = f.get("mimeType").and_then(|v| v.as_str()) else {
            continue;
        };
        if !mime.starts_with("video/mp4") || !mime.contains("avc1") {
            continue;
        }
        let height = f.get("height").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        if height == 0 || height > 1080 {
            continue;
        }
        let fps = f.get("fps").and_then(|v| v.as_u64()).unwrap_or(30) as u32;
        let bitrate = f
            .get("bitrate")
            .and_then(|v| v.as_u64())
            .unwrap_or(u64::MAX);
        let content_length = f
            .get("contentLength")
            .and_then(|v| {
                v.as_str()
                    .and_then(|s| s.parse::<u64>().ok())
                    .or_else(|| v.as_u64())
            })
            .unwrap_or(0);
        let dur_secs = f
            .get("approxDurationMs")
            .and_then(|v| {
                v.as_str()
                    .and_then(|s| s.parse::<f64>().ok())
                    .or_else(|| v.as_f64())
            })
            .map(|ms| ms / 1000.0)
            .filter(|&s| s > 1.0)
            .unwrap_or(video_len_secs);

        // Prefer low-latency <=30fps 720p/480p streams for smooth blurred ambient decoding;
        // deprioritize 60fps high-bitrate streams and break ties by lowest bitrate.
        let rank = match (height, fps <= 30) {
            (680..=760, true) => 0,
            (450..=679, true) => 1,
            (340..=449, _) => 2,
            (680..=760, false) => 3,
            (450..=679, false) => 4,
            (761..=1080, _) => 5,
            _ => 6,
        };
        scored.push((
            (rank, bitrate),
            ResolvedVideoStream {
                url: url.to_string(),
                content_length,
                mime_type: "video/mp4".into(),
                user_agent: user_agent.map(str::to_string),
                duration_secs: dur_secs,
                is_music_video,
            },
        ));
    }

    scored.sort_by_key(|(key, _)| *key);
    scored.into_iter().map(|(_, s)| s).collect()
}

async fn verify_video_tail_playable(http: &Client, stream: &ResolvedVideoStream) -> bool {
    let range_header = if stream.content_length > 4096 {
        format!(
            "bytes={}-{}",
            stream.content_length - 4096,
            stream.content_length - 1
        )
    } else {
        "bytes=0-4095".to_string()
    };

    let mut req = http
        .get(&stream.url)
        .header(RANGE, range_header)
        .timeout(Duration::from_secs(5));
    if let Some(ref ua) = stream.user_agent {
        req = req.header(USER_AGENT, ua.as_str());
    }
    match req.send().await {
        Ok(resp) => resp.status().is_success() || resp.status().as_u16() == 206,
        Err(_) => false,
    }
}

/// Extract the official paired Music Video `counterpart` ID from a `WEB_REMIX /next` response
/// (`playlistPanelVideoWrapperRenderer.counterpart[0].counterpartRenderer.playlistPanelVideoRenderer.videoId`)
/// and report whether `video_id` itself is already a real video (`OMV`/`UGC`) vs a static `ATV` art track.
pub fn extract_next_counterpart_video_id(val: &Value, video_id: &str) -> (Option<String>, bool) {
    fn walk(
        v: &Value,
        target_id: &str,
        found_counterpart: &mut Option<String>,
        self_is_video: &mut bool,
    ) {
        match v {
            Value::Object(map) => {
                if let Some(wrapper) = map.get("playlistPanelVideoWrapperRenderer") {
                    let primary = wrapper.pointer("/primaryRenderer/playlistPanelVideoRenderer");
                    let primary_id = primary
                        .and_then(|p| p.get("videoId"))
                        .and_then(|s| s.as_str());
                    if primary_id == Some(target_id) {
                        let mtype = primary
                            .and_then(|p| {
                                p.pointer("/navigationEndpoint/watchEndpoint/watchEndpointMusicSupportedConfigs/watchEndpointMusicConfig/musicVideoType")
                            })
                            .and_then(|s| s.as_str())
                            .unwrap_or("");
                        if mtype.contains("OMV") || mtype.contains("UGC") {
                            *self_is_video = true;
                        }
                        if let Some(cp_id) = wrapper
                            .pointer("/counterpart/0/counterpartRenderer/playlistPanelVideoRenderer/videoId")
                            .and_then(|s| s.as_str())
                            .filter(|id| *id != target_id && is_valid_youtube_id(id))
                        {
                            *found_counterpart = Some(cp_id.to_string());
                        }
                        return;
                    }
                }
                if let Some(item) = map.get("playlistPanelVideoRenderer") {
                    if item.get("videoId").and_then(|s| s.as_str()) == Some(target_id) {
                        let mtype = item
                            .pointer("/navigationEndpoint/watchEndpoint/watchEndpointMusicSupportedConfigs/watchEndpointMusicConfig/musicVideoType")
                            .and_then(|s| s.as_str())
                            .unwrap_or("");
                        if mtype.contains("OMV") || mtype.contains("UGC") {
                            *self_is_video = true;
                        }
                    }
                }
                for child in map.values() {
                    if found_counterpart.is_some() {
                        break;
                    }
                    walk(child, target_id, found_counterpart, self_is_video);
                }
            }
            Value::Array(arr) => {
                for entry in arr {
                    if found_counterpart.is_some() {
                        break;
                    }
                    walk(entry, target_id, found_counterpart, self_is_video);
                }
            }
            _ => {}
        }
    }

    let mut counterpart = None;
    let mut self_is_video = false;
    walk(val, video_id, &mut counterpart, &mut self_is_video);
    (counterpart, self_is_video)
}

/// Clean a song title for MV search: strip `(feat. ...)`, `[Official ...]`, and bilingual dash aliases
/// like `"砂の惑星 - DUNE (feat. Hatsune Miku)"` -> `"砂の惑星"`.
pub fn clean_mv_search_title(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    // Strip parenthesized / bracketed metadata tags
    for (open, close) in [('(', ')'), ('[', ']'), ('（', '）')] {
        while let Some(start) = s.find(open) {
            if let Some(end_rel) = s[start..].find(close) {
                let end = start + end_rel + close.len_utf8();
                s.replace_range(start..end, " ");
            } else {
                break;
            }
        }
    }
    // If title has a bilingual alias separated by " - " (e.g. "砂の惑星 - DUNE"), keep the primary side
    if let Some((left, _)) = s.split_once(" - ") {
        if left.trim().chars().count() >= 2 {
            s = left.trim().to_string();
        }
    }
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

async fn lookup_ytm_counterpart_mv(http: &Client, video_id: &str) -> (Option<String>, bool) {
    let body = json!({
        "videoId": video_id,
        "enablePersistentPlaylistPanel": true,
        "isAudioOnly": false,
        "context": {
            "client": {
                "clientName": "WEB_REMIX",
                "clientVersion": YTM_WEB_CLIENT_VERSION,
                "hl": "en",
                "gl": "US"
            }
        }
    });

    let Ok(resp) = http
        .post(YTM_NEXT_URL)
        .header("Origin", "https://music.youtube.com")
        .header("Referer", "https://music.youtube.com/")
        .header("X-YouTube-Client-Name", "67")
        .header("X-YouTube-Client-Version", YTM_WEB_CLIENT_VERSION)
        .header("Cookie", "SOCS=CAI")
        .json(&body)
        .timeout(Duration::from_secs(5))
        .send()
        .await
    else {
        return (None, false);
    };
    if !resp.status().is_success() {
        return (None, false);
    }
    let Ok(val) = read_bounded_json_value(resp, MAX_INNERTUBE_JSON_BYTES).await else {
        return (None, false);
    };
    extract_next_counterpart_video_id(&val, video_id)
}

fn title_matches_mv(candidate_title: &str, core_title: &str, raw_title: &str) -> bool {
    let cand = normalize_track_key(candidate_title);
    let core = normalize_track_key(core_title);
    let full = normalize_track_key(raw_title);
    if cand.is_empty() || core.is_empty() {
        return false;
    }
    if cand.contains(&core) || core.contains(&cand) || cand.contains(&full) {
        return true;
    }
    if strsim::jaro_winkler(&cand, &core) >= 0.72 {
        return true;
    }
    // Check significant words (len >= 3) overlap for bilingual / decorated MV titles
    let core_words: Vec<&str> = core
        .split_whitespace()
        .filter(|w| w.chars().count() >= 3)
        .collect();
    !core_words.is_empty() && core_words.iter().all(|w| cand.contains(w))
}

/// Resolve a muted ambient music-video stream using a 3-tier Official MV cascade:
/// 1. Native YouTube Music Song->Video `counterpart` link (`/youtubei/v1/next`)
/// 2. Cleaned-title YouTube Music Video search (`music_search_videos`)
/// 3. General YouTube Official MV search (`rp.query().search`)
///
/// Never streams static album-cover `ATV` MP4s when no real MV exists.
pub async fn resolve_ambient_video_stream(
    http: &Client,
    rp: &RustyPipe,
    video_id: &str,
    title: &str,
    artist: &str,
) -> Option<ResolvedVideoStream> {
    if !is_valid_youtube_id(video_id) {
        return None;
    }

    let clean_artist = clean_ytm_track_subtitle(artist);
    let core_title = clean_mv_search_title(title);

    // Tier 1: Native YouTube Music Song <-> Video counterpart (fastest & most authoritative!)
    let (counterpart_id, self_is_video) = lookup_ytm_counterpart_mv(http, video_id).await;
    let mut target_id: Option<String> = counterpart_id;
    let mut is_music_video = target_id.is_some() || self_is_video;
    if target_id.is_none() && self_is_video {
        target_id = Some(video_id.to_string());
    }

    // Tier 2: YouTube Music Videos search with cleaned title (handles channel aliases like HACHI -> Kenshi Yonezu)
    if target_id.is_none() && !core_title.is_empty() {
        let search_q = if clean_artist.is_empty() {
            core_title.clone()
        } else {
            format!("{core_title} {clean_artist}")
        };
        let q = rp.query();
        if let Ok(Ok(res)) = timeout(Duration::from_secs(5), q.music_search_videos(&search_q)).await
        {
            if let Some(mv) = res.items.items.iter().take(6).find(|v| {
                v.id != video_id
                    && is_valid_youtube_id(&v.id)
                    && title_matches_mv(&v.name, &core_title, title)
            }) {
                target_id = Some(mv.id.clone());
                is_music_video = true;
            }
        }
    }

    // Tier 3: General YouTube MV search fallback (excluding static Topic/Audio/Lyrics videos)
    if target_id.is_none() && !core_title.is_empty() {
        let search_q = format!("{core_title} {clean_artist} MV");
        let q = rp.query();
        if let Ok(Ok(res)) = timeout(
            Duration::from_secs(5),
            q.search::<rustypipe::model::VideoItem, _>(&search_q),
        )
        .await
        {
            if let Some(mv) = res.items.items.iter().take(6).find(|v| {
                let lower_name = v.name.to_lowercase();
                let ch_name = v
                    .channel
                    .as_ref()
                    .map(|c| c.name.to_lowercase())
                    .unwrap_or_default();
                let is_static = ch_name.ends_with("- topic")
                    || lower_name.contains("official audio")
                    || lower_name.contains("lyric video")
                    || lower_name.contains("lyrics");
                !is_static
                    && v.id != video_id
                    && is_valid_youtube_id(&v.id)
                    && title_matches_mv(&v.name, &core_title, title)
            }) {
                target_id = Some(mv.id.clone());
                is_music_video = true;
            }
        }
    }

    // If track is a static album-art ATV and no real MV was found, let Cover Stage show soft blurred artwork glow
    let target_id = target_id?;

    let visitor_data = get_or_fetch_visitor_data(http).await;
    let tiers = [
        InnertubePlayerClient::VisionOs,
        InnertubePlayerClient::VisionOsLegacy,
        InnertubePlayerClient::AndroidVr,
        InnertubePlayerClient::Ios,
    ];

    for tier in tiers {
        let (mut client_obj, ua, _) = tier.client_payload();
        if let Some(ref vd) = visitor_data {
            client_obj["visitorData"] = json!(vd);
        }

        let body = json!({
            "videoId": target_id,
            "context": { "client": client_obj },
            "contentCheckOk": true,
            "racyCheckOk": true
        });
        let mut req = http
            .post(YT_PLAYER_GAPIS_URL)
            .header(USER_AGENT, ua)
            .timeout(Duration::from_secs(6))
            .json(&body);
        if let Some(ref vd) = visitor_data {
            req = req.header("X-Goog-Visitor-Id", vd.as_str());
        }

        let Ok(resp) = req.send().await else {
            continue;
        };
        if !resp.status().is_success() {
            continue;
        }
        let Ok(val) = read_bounded_json_value(resp, MAX_INNERTUBE_JSON_BYTES).await else {
            continue;
        };

        let candidates = parse_innertube_player_video_streams(&val, Some(ua), is_music_video);
        for cand in candidates.into_iter().take(2) {
            if verify_video_tail_playable(http, &cand).await {
                return Some(cand);
            }
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ytm::VISIONOS_UA;

    #[test]
    fn parses_innertube_video_streams_preferring_720p_avc1_mp4() {
        let sample = json!({
            "videoDetails": { "lengthSeconds": "214" },
            "streamingData": {
                "adaptiveFormats": [
                    {
                        "url": "https://rr1.googlevideo.com/vp9",
                        "mimeType": "video/webm; codecs=\"vp9\"",
                        "height": 720,
                        "contentLength": "9000000"
                    },
                    {
                        "url": "https://rr1.googlevideo.com/avc1080",
                        "mimeType": "video/mp4; codecs=\"avc1.640028\"",
                        "height": 1080,
                        "contentLength": "18000000"
                    },
                    {
                        "url": "https://rr1.googlevideo.com/avc720_60",
                        "mimeType": "video/mp4; codecs=\"avc1.640020\"",
                        "height": 720,
                        "fps": 60,
                        "bitrate": 3200000,
                        "contentLength": "14000000"
                    },
                    {
                        "url": "https://rr1.googlevideo.com/avc720",
                        "mimeType": "video/mp4; codecs=\"avc1.4d401f\"",
                        "height": 720,
                        "fps": 30,
                        "bitrate": 1100000,
                        "contentLength": "8500000",
                        "approxDurationMs": "214500"
                    },
                    {
                        "url": "https://rr1.googlevideo.com/avc480",
                        "mimeType": "video/mp4; codecs=\"avc1.4d401e\"",
                        "height": 480,
                        "fps": 30,
                        "bitrate": 620000,
                        "contentLength": "4200000"
                    },
                    {
                        "url": "http://rr1.googlevideo.com/insecure720",
                        "mimeType": "video/mp4; codecs=\"avc1.4d401f\"",
                        "height": 720,
                        "fps": 30,
                        "bitrate": 500000,
                        "contentLength": "4000000"
                    },
                    {
                        "url": "https://127.0.0.1/loopback720",
                        "mimeType": "video/mp4; codecs=\"avc1.4d401f\"",
                        "height": 720,
                        "fps": 30,
                        "bitrate": 500000,
                        "contentLength": "4000000"
                    }
                ]
            }
        });
        let streams = parse_innertube_player_video_streams(&sample, Some(VISIONOS_UA), true);
        assert_eq!(streams.len(), 4);
        assert!(
            streams
                .iter()
                .all(|s| s.url.starts_with("https://rr1.googlevideo.com/"))
        );
        assert_eq!(streams[0].url, "https://rr1.googlevideo.com/avc720");
        assert_eq!(streams[1].url, "https://rr1.googlevideo.com/avc480");
        assert_eq!(streams[2].url, "https://rr1.googlevideo.com/avc720_60");
        assert_eq!(streams[3].url, "https://rr1.googlevideo.com/avc1080");
        assert!(streams[0].is_music_video);
        assert!((streams[0].duration_secs - 214.5).abs() < 0.01);
    }

    #[test]
    fn extracts_ytm_counterpart_music_video_and_cleans_mv_titles() {
        assert_eq!(
            clean_mv_search_title("砂の惑星 - DUNE (feat. Hatsune Miku)"),
            "砂の惑星"
        );
        assert_eq!(
            clean_mv_search_title("SLOW DANCING IN THE DARK [Official Audio]"),
            "SLOW DANCING IN THE DARK"
        );

        let next_sample = json!({
            "contents": {
                "playlistPanelRenderer": {
                    "contents": [{
                        "playlistPanelVideoWrapperRenderer": {
                            "primaryRenderer": {
                                "playlistPanelVideoRenderer": {
                                    "videoId": "atv_track_123",
                                    "navigationEndpoint": {
                                        "watchEndpoint": {
                                            "watchEndpointMusicSupportedConfigs": {
                                                "watchEndpointMusicConfig": {
                                                    "musicVideoType": "MUSIC_VIDEO_TYPE_ATV"
                                                }
                                            }
                                        }
                                    }
                                }
                            },
                            "counterpart": [{
                                "counterpartRenderer": {
                                    "playlistPanelVideoRenderer": {
                                        "videoId": "AS4q9yaWJkI"
                                    }
                                }
                            }]
                        }
                    }]
                }
            }
        });
        let (cp, self_is_vid) = extract_next_counterpart_video_id(&next_sample, "atv_track_123");
        assert_eq!(cp.as_deref(), Some("AS4q9yaWJkI"));
        assert!(!self_is_vid);
    }
}
