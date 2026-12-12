use crate::auth::YTM_WEB_CLIENT_VERSION;
use crate::config::{DoNotTrackConfig, LyricsProviderId};
use crate::models::{LyricLine, LyricsResult};
use crate::net::read_bounded_json_checked;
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
                "clientVersion": YTM_WEB_CLIENT_VERSION,
                "hl": "en",
                "gl": "US"
            }
        }
    });

    let next_resp = http
        .post(YTM_NEXT_URL)
        .headers(headers.clone())
        .json(&next_body)
        .send()
        .await
        .ok()?;
    let next_json: Value = read_bounded_json_checked(next_resp, super::MAX_LYRICS_RESPONSE_BYTES)
        .await
        .ok()?;

    let browse_id = extract_lyrics_browse_id(&next_json)?;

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

    let browse_resp = http
        .post(YTM_BROWSE_URL)
        .headers(headers)
        .json(&browse_body)
        .send()
        .await
        .ok()?;
    let browse_json: Value =
        read_bounded_json_checked(browse_resp, super::MAX_LYRICS_RESPONSE_BYTES)
            .await
            .ok()?;

    // Check timed lyrics path
    if let Some(res) = parse_timed_lyrics_response(&browse_json, title, artist) {
        return Some(res);
    }

    // Check plain lyrics fallback path
    parse_plain_lyrics_response(&browse_json, title, artist)
}

fn extract_lyrics_browse_id(next_json: &Value) -> Option<String> {
    let tabs = next_json
        .pointer("/contents/singleColumnMusicWatchNextResultsRenderer/tabbedRenderer/watchNextTabbedResultsRenderer/tabs")?
        .as_array()?;

    tabs.iter().find_map(|tab| {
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
    })
}

fn parse_timed_lyrics_response(
    browse_json: &Value,
    title: &str,
    artist: &str,
) -> Option<LyricsResult> {
    let timed_arr = browse_json
        .pointer("/contents/elementRenderer/newElement/type/componentType/model/timedLyricsModel/lyricsData/timedLyricsData")
        .and_then(|v| v.as_array())?;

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

    if lines.is_empty() {
        return None;
    }

    Some(LyricsResult {
        provider: LyricsProviderId::Ytmusic,
        title: title.to_string(),
        artist: artist.to_string(),
        synced: true,
        inexact: false,
        instrumental: false,
        lines,
        plain_text: None,
        romanized_plain_text: None,
    })
}

fn parse_plain_lyrics_response(
    browse_json: &Value,
    title: &str,
    artist: &str,
) -> Option<LyricsResult> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_lyrics_tab_browse_id_and_ignores_other_tabs() {
        let next_json = json!({
            "contents": {
                "singleColumnMusicWatchNextResultsRenderer": {
                    "tabbedRenderer": {
                        "watchNextTabbedResultsRenderer": {
                            "tabs": [
                                {
                                    "tabRenderer": {
                                        "endpoint": {
                                            "browseEndpoint": {
                                                "browseId": "MPTRt_related",
                                                "browseEndpointContextSupportedConfigs": {
                                                    "browseEndpointContextMusicConfig": {
                                                        "pageType": "MUSIC_PAGE_TYPE_TRACK_RELATED"
                                                    }
                                                }
                                            }
                                        }
                                    }
                                },
                                {
                                    "tabRenderer": {
                                        "endpoint": {
                                            "browseEndpoint": {
                                                "browseId": "MPLYt_abc123",
                                                "browseEndpointContextSupportedConfigs": {
                                                    "browseEndpointContextMusicConfig": {
                                                        "pageType": "MUSIC_PAGE_TYPE_TRACK_LYRICS"
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            ]
                        }
                    }
                }
            }
        });

        assert_eq!(
            extract_lyrics_browse_id(&next_json),
            Some("MPLYt_abc123".to_string())
        );

        let without_lyrics_tab = json!({
            "contents": {
                "singleColumnMusicWatchNextResultsRenderer": {
                    "tabbedRenderer": {
                        "watchNextTabbedResultsRenderer": {
                            "tabs": [
                                {
                                    "tabRenderer": {
                                        "endpoint": {
                                            "browseEndpoint": {
                                                "browseId": "MPTRt_related",
                                                "browseEndpointContextSupportedConfigs": {
                                                    "browseEndpointContextMusicConfig": {
                                                        "pageType": "MUSIC_PAGE_TYPE_TRACK_RELATED"
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            ]
                        }
                    }
                }
            }
        });

        assert_eq!(extract_lyrics_browse_id(&without_lyrics_tab), None);
        assert_eq!(extract_lyrics_browse_id(&json!({})), None);
    }

    #[test]
    fn parses_timed_lyrics_normalizing_music_note_interlude_and_skipping_malformed_cues() {
        let browse_json = json!({
            "contents": {
                "elementRenderer": {
                    "newElement": {
                        "type": {
                            "componentType": {
                                "model": {
                                    "timedLyricsModel": {
                                        "lyricsData": {
                                            "timedLyricsData": [
                                                {
                                                    "lyricLine": "  First line  ",
                                                    "cueRange": {
                                                        "startTimeMilliseconds": "1000",
                                                        "endTimeMilliseconds": "4500"
                                                    }
                                                },
                                                {
                                                    "lyricLine": " ♪ ",
                                                    "cueRange": {
                                                        "startTimeMilliseconds": "4500",
                                                        "endTimeMilliseconds": "6000"
                                                    }
                                                },
                                                {
                                                    "lyricLine": "Reversed range",
                                                    "cueRange": {
                                                        "startTimeMilliseconds": "9000",
                                                        "endTimeMilliseconds": "8000"
                                                    }
                                                },
                                                {
                                                    "lyricLine": "Non-numeric start",
                                                    "cueRange": {
                                                        "startTimeMilliseconds": "not-a-number",
                                                        "endTimeMilliseconds": "10000"
                                                    }
                                                },
                                                {
                                                    "lyricLine": "Missing cueRange"
                                                }
                                            ]
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        });

        let result = parse_timed_lyrics_response(&browse_json, "Track", "Artist")
            .expect("should parse valid timed lyrics");
        assert_eq!(result.provider, LyricsProviderId::Ytmusic);
        assert_eq!(result.title, "Track");
        assert_eq!(result.artist, "Artist");
        assert!(result.synced);
        assert_eq!(result.plain_text, None);
        assert_eq!(result.lines.len(), 3);

        assert_eq!(result.lines[0].time_ms, 1000);
        assert_eq!(result.lines[0].duration_ms, 3500);
        assert_eq!(result.lines[0].text, "First line");

        assert_eq!(result.lines[1].time_ms, 4500);
        assert_eq!(result.lines[1].duration_ms, 1500);
        assert_eq!(result.lines[1].text, "");

        assert_eq!(result.lines[2].time_ms, 9000);
        assert_eq!(result.lines[2].duration_ms, 0);
        assert_eq!(result.lines[2].text, "Reversed range");

        let only_malformed = json!({
            "contents": {
                "elementRenderer": {
                    "newElement": {
                        "type": {
                            "componentType": {
                                "model": {
                                    "timedLyricsModel": {
                                        "lyricsData": {
                                            "timedLyricsData": [
                                                {
                                                    "lyricLine": "Broken",
                                                    "cueRange": {
                                                        "startTimeMilliseconds": "bad",
                                                        "endTimeMilliseconds": "2000"
                                                    }
                                                }
                                            ]
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        });
        assert!(parse_timed_lyrics_response(&only_malformed, "Track", "Artist").is_none());
    }

    #[test]
    fn parses_plain_lyrics_and_rejects_unavailable_placeholder() {
        let make_plain = |runs: Value| {
            json!({
                "contents": {
                    "sectionListRenderer": {
                        "contents": [
                            {
                                "musicDescriptionShelfRenderer": {
                                    "description": {
                                        "runs": runs
                                    }
                                }
                            }
                        ]
                    }
                }
            })
        };

        let valid = make_plain(json!([
            { "text": "Verse one\n" },
            { "text": "Verse two" }
        ]));
        let result =
            parse_plain_lyrics_response(&valid, "Song", "Band").expect("should parse plain lyrics");
        assert_eq!(result.provider, LyricsProviderId::Ytmusic);
        assert_eq!(result.title, "Song");
        assert_eq!(result.artist, "Band");
        assert!(!result.synced);
        assert!(result.lines.is_empty());
        assert_eq!(result.plain_text.as_deref(), Some("Verse one\nVerse two"));

        let empty = make_plain(json!([{ "text": "   \n\t  " }]));
        assert!(parse_plain_lyrics_response(&empty, "Song", "Band").is_none());

        let unavailable = make_plain(json!([{ "text": "  lyrics not available  " }]));
        assert!(parse_plain_lyrics_response(&unavailable, "Song", "Band").is_none());

        let unavailable_upper = make_plain(json!([{ "text": "LYRICS NOT AVAILABLE" }]));
        assert!(parse_plain_lyrics_response(&unavailable_upper, "Song", "Band").is_none());
    }
}
