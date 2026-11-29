use crate::auth::{YTM_WEB_CLIENT_VERSION, build_web_remix_auth_headers};
use crate::config::{CodecPreference, DoNotTrackConfig, QualityChangerConfig, QualityPreference};
use crate::models::{
    AudioStreamInfo, CollectionDetail, HomeShelf, LibraryData, ResolvedAudioStream,
    ResolvedVideoStream, ShelfItem, TrackItem,
};
use crate::plugins::do_not_track::DoNotTrackGuard;
use reqwest::Client;
use reqwest::header::{RANGE, USER_AGENT};
use rustypipe::client::RustyPipe;
use rustypipe::model::{AlbumType, AudioCodec, Thumbnail, TrackType};
use serde_json::{Value, json};
use std::sync::OnceLock;
use std::time::Duration;
use tokio::sync::RwLock;
use tokio::time::timeout;

const YTM_BROWSE_URL: &str = "https://music.youtube.com/youtubei/v1/browse?prettyPrint=false";
const YTM_NEXT_URL: &str = "https://music.youtube.com/youtubei/v1/next?prettyPrint=false";
const YTM_LIKE_URL: &str = "https://music.youtube.com/youtubei/v1/like/like?prettyPrint=false";
const YTM_REMOVE_LIKE_URL: &str =
    "https://music.youtube.com/youtubei/v1/like/removelike?prettyPrint=false";
const TV_BROWSE_URL: &str = "https://www.youtube.com/youtubei/v1/browse?prettyPrint=false";
const YT_PLAYER_GAPIS_URL: &str =
    "https://youtubei.googleapis.com/youtubei/v1/player?prettyPrint=false";
const YT_VISITOR_ID_URL: &str = "https://www.youtube.com/youtubei/v1/visitor_id?prettyPrint=false";
const YT_DATA_API_BASE: &str = "https://www.googleapis.com/youtube/v3";

const VISIONOS_UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Safari/605.1.15";
const ANDROID_VR_UA: &str = "com.google.android.apps.youtube.vr.oculus/1.65.10 (Linux; U; Android 12L; eureka-user Build/SQ3A.220605.009.A1) gzip";
const IOS_UA: &str =
    "com.google.ios.youtube/20.10.4 (iPhone16,2; U; CPU iOS 18_3_2 like Mac OS X;)";

static VISITOR_DATA_CACHE: OnceLock<RwLock<Option<String>>> = OnceLock::new();

async fn get_or_fetch_visitor_data(http: &Client) -> Option<String> {
    let lock = VISITOR_DATA_CACHE.get_or_init(|| RwLock::new(None));
    if let Some(cached) = lock.read().await.clone() {
        return Some(cached);
    }

    let body = json!({
        "context": {
            "client": {
                "clientName": "WEB",
                "clientVersion": "2.20250401.01.00",
                "hl": "en",
                "gl": "US"
            }
        }
    });

    let fetched = http
        .post(YT_VISITOR_ID_URL)
        .json(&body)
        .timeout(std::time::Duration::from_secs(8))
        .send()
        .await
        .ok()
        .filter(|r| r.status().is_success())?
        .json::<Value>()
        .await
        .ok()?
        .pointer("/responseContext/visitorData")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string)?;

    *lock.write().await = Some(fetched.clone());
    Some(fetched)
}

pub fn validate_yt_dlp_path(custom_path: &str) -> Result<String, String> {
    if custom_path.chars().any(|c| c.is_control()) {
        return Err("yt-dlp path must not contain control characters".into());
    }
    let trimmed = custom_path.trim();
    if trimmed.is_empty() {
        return Ok("yt-dlp".to_string());
    }
    let path = std::path::Path::new(trimmed);
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());
    if !matches!(ext.as_deref(), None | Some("exe")) {
        return Err("Custom yt-dlp path must point to a yt-dlp executable".into());
    }
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase());
    match stem.as_deref() {
        Some("yt-dlp") | Some("yt-dlp_x86") => Ok(trimmed.to_string()),
        _ => Err("Custom yt-dlp path must point to a yt-dlp executable".into()),
    }
}

pub fn is_valid_youtube_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub fn normalize_thumbnail_url(url: &str) -> String {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        String::new()
    } else if trimmed.starts_with("//") {
        format!("https:{trimmed}")
    } else {
        trimmed.to_string()
    }
}

fn best_thumbnail(thumbs: &[Thumbnail]) -> String {
    thumbs
        .iter()
        .max_by_key(|t| t.width)
        .map(|t| normalize_thumbnail_url(&t.url))
        .unwrap_or_default()
}

fn best_json_thumbnail(val: &Value) -> String {
    val.as_array()
        .and_then(|arr| arr.last())
        .and_then(|t| t.get("url"))
        .and_then(|u| u.as_str())
        .map(normalize_thumbnail_url)
        .unwrap_or_default()
}

fn extract_text(val: Option<&Value>) -> String {
    let Some(v) = val else {
        return String::new();
    };
    if let Some(s) = v.get("simpleText").and_then(|t| t.as_str()) {
        return s.trim().to_string();
    }
    if let Some(runs) = v.get("runs").and_then(|r| r.as_array()) {
        return runs
            .iter()
            .filter_map(|r| r.get("text").and_then(|t| t.as_str()))
            .collect::<String>()
            .trim()
            .to_string();
    }
    String::new()
}

fn extract_artist_id_from_runs(runs: Option<&[Value]>) -> Option<String> {
    let runs = runs?;
    for r in runs {
        if let Some(bid) = r
            .pointer("/navigationEndpoint/browseEndpoint/browseId")
            .and_then(|v| v.as_str())
        {
            if bid.starts_with("UC") && is_valid_youtube_id(bid) {
                return Some(bid.to_string());
            }
        }
    }
    None
}

fn parse_duration_text(text: &str) -> u32 {
    let parts: Vec<u32> = text
        .trim()
        .split(':')
        .filter_map(|p| p.parse::<u32>().ok())
        .collect();
    match parts.as_slice() {
        [m, s] => m * 60 + s,
        [h, m, s] => h * 3600 + m * 60 + s,
        _ => 0,
    }
}

fn parse_iso8601_duration(iso: &str) -> u32 {
    // Parses YouTube Data API v3 durations like "PT3M42S" or "PT1H2M5S"
    let s = iso.trim().strip_prefix("PT").unwrap_or("");
    let mut num = 0u32;
    let mut total = 0u32;
    for ch in s.chars() {
        if let Some(d) = ch.to_digit(10) {
            num = num * 10 + d;
        } else {
            match ch {
                'H' => total += num * 3600,
                'M' => total += num * 60,
                'S' => total += num,
                _ => {}
            }
            num = 0;
        }
    }
    total
}

fn map_rp_track(t: &rustypipe::model::TrackItem) -> TrackItem {
    let artist = if !t.artists.is_empty() {
        t.artists
            .iter()
            .map(|a| a.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    } else {
        "Unknown Artist".into()
    };

    let thumb = best_thumbnail(&t.cover);
    TrackItem {
        video_id: t.id.clone(),
        title: t.name.clone(),
        artist,
        artist_id: t.artist_id.clone(),
        album: t.album.as_ref().map(|a| a.name.clone()),
        album_id: t.album.as_ref().map(|a| a.id.clone()),
        duration_secs: t.duration.unwrap_or(0),
        thumbnail_url: if thumb.is_empty() && !t.id.is_empty() {
            format!("https://i.ytimg.com/vi/{}/hqdefault.jpg", t.id)
        } else {
            thumb
        },
    }
}

fn track_to_shelf_item(t: &TrackItem) -> ShelfItem {
    ShelfItem {
        id: t.video_id.clone(),
        title: t.title.clone(),
        subtitle: clean_ytm_track_subtitle(&t.artist),
        thumbnail_url: t.thumbnail_url.clone(),
        kind: "track".into(),
        video_id: Some(t.video_id.clone()),
        duration_secs: Some(t.duration_secs),
        artist_id: t.artist_id.clone(),
    }
}

/// Execute an authenticated `TVHTML5` InnerTube `/browse` request using the OAuth Bearer token.
async fn tv_browse(http: &Client, access_token: &str, browse_id: &str) -> Result<Value, String> {
    let body = json!({
        "browseId": browse_id,
        "context": {
            "client": {
                "clientName": "TVHTML5",
                "clientVersion": "7.20250401.16.00",
                "hl": "en",
                "gl": "US"
            }
        }
    });

    let resp = http
        .post(TV_BROWSE_URL)
        .header("Authorization", format!("Bearer {access_token}"))
        .header("Origin", "https://www.youtube.com")
        .header("Referer", "https://www.youtube.com/tv")
        .header("X-YouTube-Client-Name", "7")
        .header("X-YouTube-Client-Version", "7.20250401.16.00")
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("TVHTML5 browse network error: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("TVHTML5 browse HTTP {}", resp.status()));
    }

    resp.json::<Value>()
        .await
        .map_err(|e| format!("TVHTML5 browse JSON error: {e}"))
}

/// Recursively extract track tiles (`tileRenderer`, `gridVideoRenderer`, `playlistVideoRenderer`, `videoRenderer`)
/// from any `TVHTML5` browse JSON response.
pub fn extract_tv_tracks(val: &Value, out: &mut Vec<TrackItem>, limit: usize) {
    if out.len() >= limit {
        return;
    }
    match val {
        Value::Object(map) => {
            if let Some(tile) = map.get("tileRenderer") {
                if let Some(vid) = tile
                    .pointer("/onSelectCommand/watchEndpoint/videoId")
                    .and_then(|v| v.as_str())
                {
                    let title = extract_text(tile.pointer("/metadata/tileMetadataRenderer/title"));
                    let artist = tile
                        .pointer("/metadata/tileMetadataRenderer/lines/0/lineRenderer/items/0/lineItemRenderer/text")
                        .map(|v| extract_text(Some(v)))
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "YouTube Music".into());
                    let dur_text = tile
                        .pointer("/header/tileHeaderRenderer/thumbnailOverlays/0/thumbnailOverlayTimeStatusRenderer/text")
                        .map(|v| extract_text(Some(v)))
                        .unwrap_or_default();
                    let thumb = best_json_thumbnail(
                        tile.pointer("/header/tileHeaderRenderer/thumbnail/thumbnails")
                            .unwrap_or(&Value::Null),
                    );
                    if !title.is_empty() && !out.iter().any(|t| t.video_id == vid) {
                        out.push(TrackItem {
                            video_id: vid.to_string(),
                            title,
                            artist,
                            artist_id: None,
                            album: None,
                            album_id: None,
                            duration_secs: parse_duration_text(&dur_text),
                            thumbnail_url: if thumb.is_empty() {
                                format!("https://i.ytimg.com/vi/{vid}/hqdefault.jpg")
                            } else {
                                thumb
                            },
                        });
                        return;
                    }
                }
            }

            for key in [
                "playlistVideoRenderer",
                "gridVideoRenderer",
                "videoRenderer",
            ] {
                if let Some(vr) = map.get(key) {
                    if let Some(vid) = vr.get("videoId").and_then(|v| v.as_str()) {
                        let title = extract_text(vr.get("title"));
                        let artist = extract_text(
                            vr.get("shortBylineText")
                                .or_else(|| vr.get("longBylineText"))
                                .or_else(|| vr.get("ownerText")),
                        );
                        let dur_text = extract_text(vr.get("lengthText"));
                        let thumb = best_json_thumbnail(
                            vr.pointer("/thumbnail/thumbnails").unwrap_or(&Value::Null),
                        );
                        if !title.is_empty() && !out.iter().any(|t| t.video_id == vid) {
                            out.push(TrackItem {
                                video_id: vid.to_string(),
                                title,
                                artist: if artist.is_empty() {
                                    "YouTube Music".into()
                                } else {
                                    artist
                                },
                                artist_id: None,
                                album: None,
                                album_id: None,
                                duration_secs: parse_duration_text(&dur_text),
                                thumbnail_url: if thumb.is_empty() {
                                    format!("https://i.ytimg.com/vi/{vid}/hqdefault.jpg")
                                } else {
                                    thumb
                                },
                            });
                            return;
                        }
                    }
                }
            }

            for child in map.values() {
                if out.len() >= limit {
                    break;
                }
                extract_tv_tracks(child, out, limit);
            }
        }
        Value::Array(arr) => {
            for item in arr {
                if out.len() >= limit {
                    break;
                }
                extract_tv_tracks(item, out, limit);
            }
        }
        _ => {}
    }
}

/// Recursively extract user playlists from `TVHTML5` library browse responses.
pub fn extract_tv_playlists(val: &Value, out: &mut Vec<ShelfItem>, limit: usize) {
    if out.len() >= limit {
        return;
    }
    match val {
        Value::Object(map) => {
            if let Some(tile) = map.get("tileRenderer") {
                if let Some(browse_id) = tile
                    .pointer("/onSelectCommand/browseEndpoint/browseId")
                    .and_then(|v| v.as_str())
                {
                    if browse_id.starts_with("VL") || browse_id.starts_with("PL") {
                        let clean_id = browse_id.strip_prefix("VL").unwrap_or(browse_id);
                        let title =
                            extract_text(tile.pointer("/metadata/tileMetadataRenderer/title"));
                        let subtitle = tile
                            .pointer("/metadata/tileMetadataRenderer/lines/0/lineRenderer/items/0/lineItemRenderer/text")
                            .map(|v| extract_text(Some(v)))
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| "Playlist".into());
                        let thumb = best_json_thumbnail(
                            tile.pointer("/header/tileHeaderRenderer/thumbnail/thumbnails")
                                .unwrap_or(&Value::Null),
                        );
                        if !title.is_empty()
                            && clean_id != "WL"
                            && !out.iter().any(|p| p.id == clean_id)
                        {
                            out.push(ShelfItem {
                                id: clean_id.to_string(),
                                title,
                                subtitle,
                                thumbnail_url: thumb,
                                kind: "playlist".into(),
                                video_id: None,
                                duration_secs: None,
                                artist_id: None,
                            });
                            return;
                        }
                    }
                }
            }
            if let Some(pl) = map
                .get("gridPlaylistRenderer")
                .or_else(|| map.get("playlistRenderer"))
            {
                if let Some(pid) = pl.get("playlistId").and_then(|v| v.as_str()) {
                    let title = extract_text(pl.get("title"));
                    let count = extract_text(pl.get("videoCountText"));
                    let thumb = best_json_thumbnail(
                        pl.pointer("/thumbnail/thumbnails")
                            .or_else(|| pl.pointer("/thumbnails/0/thumbnails"))
                            .unwrap_or(&Value::Null),
                    );
                    if !title.is_empty() && !out.iter().any(|p| p.id == pid) {
                        out.push(ShelfItem {
                            id: pid.to_string(),
                            title,
                            subtitle: if count.is_empty() {
                                "Playlist".into()
                            } else {
                                count
                            },
                            thumbnail_url: thumb,
                            kind: "playlist".into(),
                            video_id: None,
                            duration_secs: None,
                            artist_id: None,
                        });
                        return;
                    }
                }
            }
            for child in map.values() {
                if out.len() >= limit {
                    break;
                }
                extract_tv_playlists(child, out, limit);
            }
        }
        Value::Array(arr) => {
            for item in arr {
                if out.len() >= limit {
                    break;
                }
                extract_tv_playlists(item, out, limit);
            }
        }
        _ => {}
    }
}

/// Official YouTube Data API v3: fetch user's playlists (`playlists?part=snippet,contentDetails&mine=true`).
async fn fetch_data_api_playlists(
    http: &Client,
    access_token: &str,
) -> Result<Vec<ShelfItem>, String> {
    let resp = http
        .get(format!(
            "{YT_DATA_API_BASE}/playlists?part=snippet,contentDetails&mine=true&maxResults=50"
        ))
        .header("Authorization", format!("Bearer {access_token}"))
        .send()
        .await
        .map_err(|e| e.to_string())?;

    if !resp.status().is_success() {
        return Err(format!("Data API playlists HTTP {}", resp.status()));
    }
    let val: Value = resp.json().await.map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    if let Some(items) = val.get("items").and_then(|v| v.as_array()) {
        for item in items {
            let Some(id) = item.get("id").and_then(|v| v.as_str()) else {
                continue;
            };
            let title = item
                .pointer("/snippet/title")
                .and_then(|v| v.as_str())
                .unwrap_or("Untitled Playlist")
                .to_string();
            let count = item
                .pointer("/contentDetails/itemCount")
                .and_then(|v| v.as_u64())
                .map(|c| format!("{c} tracks"))
                .unwrap_or_else(|| "Playlist".into());
            let thumb = item
                .pointer("/snippet/thumbnails/high/url")
                .or_else(|| item.pointer("/snippet/thumbnails/medium/url"))
                .or_else(|| item.pointer("/snippet/thumbnails/default/url"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();

            out.push(ShelfItem {
                id: id.to_string(),
                title,
                subtitle: count,
                thumbnail_url: thumb,
                kind: "playlist".into(),
                video_id: None,
                duration_secs: None,
                artist_id: None,
            });
        }
    }
    Ok(out)
}

/// Official YouTube Data API v3: fetch tracks inside a playlist (works for `LM`, `LL`, and private playlists!).
async fn fetch_data_api_playlist_tracks(
    http: &Client,
    access_token: &str,
    playlist_id: &str,
) -> Result<Vec<TrackItem>, String> {
    if !is_valid_youtube_id(playlist_id) {
        return Err("Invalid playlist ID".into());
    }
    let resp = http
        .get(format!("{YT_DATA_API_BASE}/playlistItems"))
        .query(&[
            ("part", "snippet,contentDetails"),
            ("playlistId", playlist_id),
            ("maxResults", "50"),
        ])
        .header("Authorization", format!("Bearer {access_token}"))
        .send()
        .await
        .map_err(|e| e.to_string())?;

    if !resp.status().is_success() {
        return Err(format!("Data API playlistItems HTTP {}", resp.status()));
    }
    let val: Value = resp.json().await.map_err(|e| e.to_string())?;
    Ok(parse_data_api_playlist_items(&val))
}

/// Official YouTube Data API v3: fetch liked videos (`videos?part=snippet,contentDetails&myRating=like`).
async fn fetch_data_api_liked_videos(
    http: &Client,
    access_token: &str,
) -> Result<Vec<TrackItem>, String> {
    let resp = http
        .get(format!(
            "{YT_DATA_API_BASE}/videos?part=snippet,contentDetails&myRating=like&maxResults=50"
        ))
        .header("Authorization", format!("Bearer {access_token}"))
        .send()
        .await
        .map_err(|e| e.to_string())?;

    if !resp.status().is_success() {
        return Err(format!("Data API liked videos HTTP {}", resp.status()));
    }
    let val: Value = resp.json().await.map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    if let Some(items) = val.get("items").and_then(|v| v.as_array()) {
        for item in items {
            let Some(vid) = item.get("id").and_then(|v| v.as_str()) else {
                continue;
            };
            let title = item
                .pointer("/snippet/title")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if title.is_empty() {
                continue;
            }
            let artist = item
                .pointer("/snippet/channelTitle")
                .and_then(|v| v.as_str())
                .unwrap_or("YouTube Music")
                .trim_end_matches(" - Topic")
                .to_string();
            let thumb = item
                .pointer("/snippet/thumbnails/high/url")
                .or_else(|| item.pointer("/snippet/thumbnails/medium/url"))
                .or_else(|| item.pointer("/snippet/thumbnails/default/url"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let dur = item
                .pointer("/contentDetails/duration")
                .and_then(|v| v.as_str())
                .map(parse_iso8601_duration)
                .unwrap_or(0);
            out.push(TrackItem {
                video_id: vid.to_string(),
                title,
                artist,
                artist_id: None,
                album: None,
                album_id: None,
                duration_secs: dur,
                thumbnail_url: thumb,
            });
        }
    }
    Ok(out)
}

pub fn parse_data_api_playlist_items(val: &Value) -> Vec<TrackItem> {
    let mut out = Vec::new();
    if let Some(items) = val.get("items").and_then(|v| v.as_array()) {
        for item in items {
            let vid = item
                .pointer("/contentDetails/videoId")
                .or_else(|| item.pointer("/snippet/resourceId/videoId"))
                .and_then(|v| v.as_str());
            let Some(video_id) = vid else {
                continue;
            };
            let title = item
                .pointer("/snippet/title")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if title.is_empty() || title == "Deleted video" || title == "Private video" {
                continue;
            }
            let artist = item
                .pointer("/snippet/videoOwnerChannelTitle")
                .or_else(|| item.pointer("/snippet/channelTitle"))
                .and_then(|v| v.as_str())
                .unwrap_or("YouTube Music")
                .trim_end_matches(" - Topic")
                .to_string();
            let thumb = item
                .pointer("/snippet/thumbnails/high/url")
                .or_else(|| item.pointer("/snippet/thumbnails/medium/url"))
                .or_else(|| item.pointer("/snippet/thumbnails/default/url"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            out.push(TrackItem {
                video_id: video_id.to_string(),
                title,
                artist,
                artist_id: None,
                album: None,
                album_id: None,
                duration_secs: 0,
                thumbnail_url: if thumb.is_empty() {
                    format!("https://i.ytimg.com/vi/{video_id}/hqdefault.jpg")
                } else {
                    thumb
                },
            });
        }
    }
    out
}

/// Execute a `music.youtube.com` (`WEB_REMIX`) `/browse` request, optionally authenticated with `SAPISIDHASH` cookies.
async fn web_remix_browse(
    http: &Client,
    cookie: Option<&str>,
    browse_id: Option<&str>,
    continuation: Option<&str>,
    dnt_cfg: Option<&DoNotTrackConfig>,
    dnt_guard: Option<&DoNotTrackGuard>,
) -> Result<Value, String> {
    let mut body = json!({
        "context": {
            "client": {
                "clientName": "WEB_REMIX",
                "clientVersion": YTM_WEB_CLIENT_VERSION,
                "hl": "en",
                "gl": "US"
            }
        }
    });
    if let Some(bid) = browse_id {
        body["browseId"] = json!(bid);
    }
    if let Some(ctoken) = continuation {
        body["continuation"] = json!(ctoken);
    }

    let url = if let Some(ctoken) = continuation {
        format!(
            "https://music.youtube.com/youtubei/v1/browse?ctoken={}&continuation={}&type=next&prettyPrint=false",
            url::form_urlencoded::byte_serialize(ctoken.as_bytes()).collect::<String>(),
            url::form_urlencoded::byte_serialize(ctoken.as_bytes()).collect::<String>(),
        )
    } else {
        YTM_BROWSE_URL.to_string()
    };

    let mut req = http.post(&url);
    if let (Some(cfg), Some(guard)) = (dnt_cfg, dnt_guard) {
        req = req.headers(guard.privacy_headers(cfg));
    }

    if let Some(cookie_str) = cookie {
        let auth_headers = build_web_remix_auth_headers(cookie_str)?;
        req = req.headers(auth_headers);
    } else {
        req = req
            .header("Origin", "https://music.youtube.com")
            .header("Referer", "https://music.youtube.com/")
            .header("X-YouTube-Client-Name", "67")
            .header("X-YouTube-Client-Version", YTM_WEB_CLIENT_VERSION)
            .header("Cookie", "SOCS=CAI");
    }

    let resp = req
        .json(&body)
        .timeout(Duration::from_secs(9))
        .send()
        .await
        .map_err(|e| format!("WEB_REMIX browse network error: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("WEB_REMIX browse HTTP {}", resp.status()));
    }

    let mut val: Value = resp
        .json()
        .await
        .map_err(|e| format!("WEB_REMIX browse json error: {e}"))?;

    if let (Some(cfg), Some(guard)) = (dnt_cfg, dnt_guard) {
        guard.prune_ad_fields(&mut val, cfg);
    }

    Ok(val)
}

/// Build the validated InnerTube `WEB_REMIX` JSON payload for `/like/like` and `/like/removelike`.
pub fn build_like_request_body(video_id: &str) -> Result<Value, String> {
    if !is_valid_youtube_id(video_id) {
        return Err("Invalid YouTube track ID.".into());
    }
    Ok(json!({
        "context": {
            "client": {
                "clientName": "WEB_REMIX",
                "clientVersion": YTM_WEB_CLIENT_VERSION,
                "hl": "en",
                "gl": "US"
            }
        },
        "target": {
            "videoId": video_id
        }
    }))
}

/// Like or unlike a track directly on `music.youtube.com` using the authenticated `SAPISIDHASH` cookie session.
pub async fn set_track_like(
    http: &Client,
    cookie: &str,
    video_id: &str,
    liked: bool,
    dnt_cfg: &DoNotTrackConfig,
    dnt_guard: &DoNotTrackGuard,
) -> Result<(), String> {
    let body = build_like_request_body(video_id)?;
    let url = if liked {
        YTM_LIKE_URL
    } else {
        YTM_REMOVE_LIKE_URL
    };
    let auth_headers = build_web_remix_auth_headers(cookie)?;
    let resp = http
        .post(url)
        .headers(dnt_guard.privacy_headers(dnt_cfg))
        .headers(auth_headers)
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("Could not reach YouTube Music: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("YouTube Music returned HTTP {}", resp.status()));
    }
    Ok(())
}

fn normalize_track_key(s: &str) -> String {
    s.trim()
        .to_lowercase()
        .replace('\u{2019}', "'")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Deduplicate artist tracks by `video_id` AND normalized `(title, lead_artist)`,
/// always keeping the higher-metadata entry (album-tagged audio track with duration over video dupes).
pub fn dedupe_artist_tracks(tracks: Vec<TrackItem>) -> Vec<TrackItem> {
    fn metadata_score(t: &TrackItem) -> u8 {
        let mut score = 0u8;
        if t.album
            .as_deref()
            .map(|a| !a.trim().is_empty())
            .unwrap_or(false)
        {
            score += 2;
        }
        if t.duration_secs > 0 {
            score += 2;
        }
        if t.artist_id.is_some() {
            score += 1;
        }
        score
    }

    let mut out: Vec<TrackItem> = Vec::with_capacity(tracks.len());
    for cand in tracks {
        let cand_title = normalize_track_key(&cand.title);
        let cand_artist = normalize_track_key(&cand.artist);
        if let Some(pos) = out.iter().position(|existing| {
            existing.video_id == cand.video_id
                || (!cand_title.is_empty()
                    && normalize_track_key(&existing.title) == cand_title
                    && (cand_artist.is_empty()
                        || normalize_track_key(&existing.artist) == cand_artist))
        }) {
            if metadata_score(&cand) > metadata_score(&out[pos]) {
                out[pos] = cand;
            }
        } else {
            out.push(cand);
        }
    }
    out
}

/// Deduplicate queue/radio tracks by `video_id` OR normalized `(title, artist)`
/// so audio-only (`ATV`) and music-video (`OMV`) variants of the same song never appear twice.
pub fn is_duplicate_track(existing: &[TrackItem], cand: &TrackItem) -> bool {
    let cand_title = normalize_track_key(&cand.title);
    let cand_artist = normalize_track_key(&cand.artist);
    existing.iter().any(|q| {
        q.video_id == cand.video_id
            || (!cand_title.is_empty()
                && !cand_artist.is_empty()
                && normalize_track_key(&q.title) == cand_title
                && normalize_track_key(&q.artist) == cand_artist)
    })
}

/// Recursively extract `musicResponsiveListItemRenderer` tracks from any `WEB_REMIX` browse / continuation JSON.
pub fn extract_web_remix_tracks(val: &Value, out: &mut Vec<TrackItem>, limit: usize) {
    if out.len() >= limit {
        return;
    }
    match val {
        Value::Object(map) => {
            if let Some(row) = map.get("musicResponsiveListItemRenderer") {
                if let Some(track) = parse_music_responsive_track(row) {
                    if !out.iter().any(|t| t.video_id == track.video_id) {
                        out.push(track);
                        return;
                    }
                }
            }
            for child in map.values() {
                if out.len() >= limit {
                    break;
                }
                extract_web_remix_tracks(child, out, limit);
            }
        }
        Value::Array(arr) => {
            for item in arr {
                if out.len() >= limit {
                    break;
                }
                extract_web_remix_tracks(item, out, limit);
            }
        }
        _ => {}
    }
}

fn parse_music_responsive_track(row: &Value) -> Option<TrackItem> {
    let video_id = row
        .pointer("/playlistItemData/videoId")
        .or_else(|| {
            row.pointer(
                "/overlay/musicItemThumbnailOverlayRenderer/content/musicPlayButtonRenderer/playNavigationEndpoint/watchEndpoint/videoId",
            )
        })
        .or_else(|| {
            row.pointer(
                "/flexColumns/0/musicResponsiveListItemFlexColumnRenderer/text/runs/0/navigationEndpoint/watchEndpoint/videoId",
            )
        })
        .and_then(|v| v.as_str())?;

    if video_id.is_empty() {
        return None;
    }

    let title = row
        .pointer("/flexColumns/0/musicResponsiveListItemFlexColumnRenderer/text/runs/0/text")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_string();

    let mut artist_parts: Vec<String> = Vec::new();
    let mut artist_id: Option<String> = None;
    let mut album: Option<String> = None;
    let mut album_id: Option<String> = None;
    let mut duration_secs = 0u32;

    if let Some(runs) = row
        .pointer("/flexColumns/1/musicResponsiveListItemFlexColumnRenderer/text/runs")
        .and_then(|v| v.as_array())
    {
        for r in runs {
            let text = r.get("text").and_then(|t| t.as_str()).unwrap_or("").trim();
            if text.is_empty() || text == "•" || text == "·" || text == "," || text == "&" {
                continue;
            }
            let parsed_dur = parse_duration_text(text);
            if parsed_dur > 0 && text.contains(':') {
                duration_secs = parsed_dur;
                continue;
            }
            let lower = text.to_ascii_lowercase();
            if lower.ends_with(" plays")
                || lower.ends_with(" views")
                || lower.ends_with(" subscribers")
                || lower.ends_with(" monthly audience")
            {
                continue;
            }
            let browse_id = r
                .pointer("/navigationEndpoint/browseEndpoint/browseId")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if browse_id.starts_with("MPREb") || browse_id.starts_with("OLAK") {
                album = Some(text.to_string());
                if album_id.is_none() && is_valid_youtube_id(browse_id) {
                    album_id = Some(browse_id.to_string());
                }
            } else {
                if artist_id.is_none()
                    && browse_id.starts_with("UC")
                    && is_valid_youtube_id(browse_id)
                {
                    artist_id = Some(browse_id.to_string());
                }
                if artist_parts.len() < 3 {
                    artist_parts.push(text.to_string());
                }
            }
        }
    }

    if album.is_none() {
        album = row
            .pointer("/flexColumns/2/musicResponsiveListItemFlexColumnRenderer/text/runs/0/text")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        if album_id.is_none() {
            album_id = row
                .pointer(
                    "/flexColumns/2/musicResponsiveListItemFlexColumnRenderer/text/runs/0/navigationEndpoint/browseEndpoint/browseId",
                )
                .and_then(|v| v.as_str())
                .filter(|id| (id.starts_with("MPREb") || id.starts_with("OLAK")) && is_valid_youtube_id(id))
                .map(str::to_string);
        }
    }

    if duration_secs == 0 {
        if let Some(fixed) = row.get("fixedColumns").and_then(|v| v.as_array()) {
            for col in fixed {
                let txt =
                    extract_text(col.pointer("/musicResponsiveListItemFixedColumnRenderer/text"));
                let parsed = parse_duration_text(&txt);
                if parsed > 0 {
                    duration_secs = parsed;
                    break;
                }
            }
        }
    }

    let thumb = best_json_thumbnail(
        row.pointer("/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails")
            .unwrap_or(&Value::Null),
    );

    Some(TrackItem {
        video_id: video_id.to_string(),
        title,
        artist: if artist_parts.is_empty() {
            "YouTube Music".into()
        } else {
            artist_parts.join(", ")
        },
        artist_id,
        album,
        album_id,
        duration_secs,
        thumbnail_url: if thumb.is_empty() {
            format!("https://i.ytimg.com/vi/{video_id}/hqdefault.jpg")
        } else {
            thumb
        },
    })
}

/// Extract the first `nextContinuationData.continuation` or `continuationCommand.token` from a `WEB_REMIX` JSON response.
pub fn extract_web_remix_continuation(val: &Value) -> Option<String> {
    match val {
        Value::Object(map) => {
            if let Some(tok) = val
                .pointer("/nextContinuationData/continuation")
                .or_else(|| val.pointer("/continuationCommand/token"))
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
            {
                return Some(tok.to_string());
            }
            for child in map.values() {
                if let Some(found) = extract_web_remix_continuation(child) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(arr) => {
            for item in arr {
                if let Some(found) = extract_web_remix_continuation(item) {
                    return Some(found);
                }
            }
            None
        }
        _ => None,
    }
}

/// Recursively extract saved playlists (`musicTwoRowItemRenderer`) from `FEmusic_liked_playlists`.
pub fn extract_web_remix_playlists(val: &Value, out: &mut Vec<ShelfItem>, limit: usize) {
    if out.len() >= limit {
        return;
    }
    match val {
        Value::Object(map) => {
            if let Some(card) = map.get("musicTwoRowItemRenderer") {
                if let Some(browse_id) = card
                    .pointer("/navigationEndpoint/browseEndpoint/browseId")
                    .and_then(|v| v.as_str())
                {
                    if browse_id.starts_with("VL") || browse_id.starts_with("PL") {
                        let clean_id = browse_id.strip_prefix("VL").unwrap_or(browse_id);
                        if clean_id != "LM" && clean_id != "SE" && clean_id != "WL" {
                            let title = card
                                .pointer("/title/runs/0/text")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .trim()
                                .to_string();
                            let subtitle = card
                                .pointer("/subtitle/runs")
                                .and_then(|v| v.as_array())
                                .map(|runs| {
                                    runs.iter()
                                        .filter_map(|r| r.get("text").and_then(|t| t.as_str()))
                                        .collect::<String>()
                                })
                                .unwrap_or_else(|| "Playlist".into());
                            let thumb = best_json_thumbnail(
                                card.pointer(
                                    "/thumbnailRenderer/musicThumbnailRenderer/thumbnail/thumbnails",
                                )
                                .unwrap_or(&Value::Null),
                            );
                            if !title.is_empty() && !out.iter().any(|p| p.id == clean_id) {
                                out.push(ShelfItem {
                                    id: clean_id.to_string(),
                                    title,
                                    subtitle: if subtitle.is_empty() {
                                        "Playlist".into()
                                    } else {
                                        subtitle
                                    },
                                    thumbnail_url: thumb,
                                    kind: "playlist".into(),
                                    video_id: None,
                                    duration_secs: None,
                                    artist_id: None,
                                });
                                return;
                            }
                        }
                    }
                }
            }
            for child in map.values() {
                if out.len() >= limit {
                    break;
                }
                extract_web_remix_playlists(child, out, limit);
            }
        }
        Value::Array(arr) => {
            for item in arr {
                if out.len() >= limit {
                    break;
                }
                extract_web_remix_playlists(item, out, limit);
            }
        }
        _ => {}
    }
}

async fn fetch_web_remix_paginated_tracks(
    http: &Client,
    cookie: &str,
    browse_id: &str,
    max_pages: usize,
    max_tracks: usize,
) -> Result<(Option<String>, Option<String>, Vec<TrackItem>), String> {
    let first = web_remix_browse(http, Some(cookie), Some(browse_id), None, None, None).await?;
    let header_title = first
        .pointer("/header/musicDetailHeaderRenderer/title/runs/0/text")
        .or_else(|| {
            first.pointer(
                "/contents/twoColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents/0/musicResponsiveHeaderRenderer/title/runs/0/text",
            )
        })
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let header_thumb = first
        .pointer("/header/musicDetailHeaderRenderer/thumbnail/croppedSquareThumbnailRenderer/thumbnail/thumbnails")
        .or_else(|| {
            first.pointer(
                "/contents/twoColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents/0/musicResponsiveHeaderRenderer/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails",
            )
        })
        .map(best_json_thumbnail)
        .filter(|s| !s.is_empty());

    let mut tracks = Vec::new();
    extract_web_remix_tracks(&first, &mut tracks, max_tracks);
    let mut next_token = extract_web_remix_continuation(&first);

    for _ in 1..max_pages {
        if tracks.len() >= max_tracks {
            break;
        }
        let Some(token) = next_token.take() else {
            break;
        };
        let Ok(page) = web_remix_browse(http, Some(cookie), None, Some(&token), None, None).await
        else {
            break;
        };
        let before = tracks.len();
        extract_web_remix_tracks(&page, &mut tracks, max_tracks);
        if tracks.len() == before {
            break;
        }
        next_token = extract_web_remix_continuation(&page);
    }

    Ok((header_title, header_thumb, tracks))
}

async fn fetch_web_remix_saved_playlists(
    http: &Client,
    cookie: &str,
    max_pages: usize,
    max_items: usize,
) -> Result<Vec<ShelfItem>, String> {
    let first = web_remix_browse(
        http,
        Some(cookie),
        Some("FEmusic_liked_playlists"),
        None,
        None,
        None,
    )
    .await?;
    let mut playlists = Vec::new();
    extract_web_remix_playlists(&first, &mut playlists, max_items);
    let mut next_token = extract_web_remix_continuation(&first);

    for _ in 1..max_pages {
        if playlists.len() >= max_items {
            break;
        }
        let Some(token) = next_token.take() else {
            break;
        };
        let Ok(page) = web_remix_browse(http, Some(cookie), None, Some(&token), None, None).await
        else {
            break;
        };
        let before = playlists.len();
        extract_web_remix_playlists(&page, &mut playlists, max_items);
        if playlists.len() == before {
            break;
        }
        next_token = extract_web_remix_continuation(&page);
    }

    Ok(playlists)
}

/// Fetch YouTube Music Home feed:
/// - When signed in via `music.youtube.com` (`WEB_REMIX`) cookie: fetches the user's 100% authentic
///   personalized `FEmusic_home` shelves directly from `music.youtube.com`.
/// - When signed in via legacy OAuth: prepends `TVHTML5` + Data API v3 shelves.
/// - Always appends Charts & New Releases from `rustypipe` if needed.
pub async fn fetch_home_shelves(
    http: &Client,
    rp: &RustyPipe,
    is_logged_in: bool,
    ytm_cookie: Option<&str>,
    local_recent: &[TrackItem],
    dnt_cfg: &DoNotTrackConfig,
    dnt_guard: &DoNotTrackGuard,
) -> Vec<HomeShelf> {
    let mut shelves: Vec<HomeShelf> = Vec::new();
    let q = rp.query();

    // Run primary personalized/public home feed + RustyPipe Charts & New Releases concurrently!
    if let Some(cookie) = ytm_cookie {
        let (ytm_res, charts_res, albums_res) = tokio::join!(
            timeout(
                Duration::from_secs(9),
                fetch_web_remix_home(http, Some(cookie), dnt_cfg, dnt_guard)
            ),
            timeout(Duration::from_secs(8), q.music_charts(None)),
            timeout(Duration::from_secs(8), q.music_new_albums()),
        );

        if let Ok(Ok(mut ytm_shelves)) = ytm_res {
            shelves.append(&mut ytm_shelves);
        }

        if !local_recent.is_empty()
            && !shelves
                .iter()
                .any(|s| s.title.eq_ignore_ascii_case("Listen Again"))
        {
            shelves.push(HomeShelf {
                title: "Listen Again".into(),
                subtitle: Some("Recently played in Bragi".into()),
                items: local_recent
                    .iter()
                    .take(12)
                    .map(track_to_shelf_item)
                    .collect(),
            });
        }

        if shelves.is_empty() {
            if let Ok(Ok(mut pub_shelves)) = timeout(
                Duration::from_secs(8),
                fetch_web_remix_home(http, None, dnt_cfg, dnt_guard),
            )
            .await
            {
                shelves.append(&mut pub_shelves);
            }
        }

        append_charts_and_new_releases(&mut shelves, charts_res, albums_res);
        return shelves;
    }

    let (pub_home_res, charts_res, albums_res) = tokio::join!(
        timeout(
            Duration::from_secs(9),
            fetch_web_remix_home(http, None, dnt_cfg, dnt_guard)
        ),
        timeout(Duration::from_secs(8), q.music_charts(None)),
        timeout(Duration::from_secs(8), q.music_new_albums()),
    );

    if is_logged_in {
        // Legacy TV OAuth fallback path
        if let Ok(token) = rp.user_auth_access_token().await {
            let (lib, tv_music) = tokio::join!(
                fetch_oauth_library_parts(http, &token),
                tv_browse(http, &token, "FEmusic")
            );

            let seed_track = lib
                .liked_tracks
                .first()
                .or_else(|| local_recent.first())
                .cloned();
            if let Some(seed) = seed_track {
                let radio = fetch_radio_up_next(http, rp, None, &seed.video_id).await;
                if !radio.is_empty() {
                    shelves.push(HomeShelf {
                        title: "Quick Picks For You".into(),
                        subtitle: Some(format!("Inspired by {}", seed.title)),
                        items: radio.iter().take(12).map(track_to_shelf_item).collect(),
                    });
                }
            }

            if !local_recent.is_empty() {
                shelves.push(HomeShelf {
                    title: "Listen Again".into(),
                    subtitle: Some("Recently played in Bragi".into()),
                    items: local_recent
                        .iter()
                        .take(12)
                        .map(track_to_shelf_item)
                        .collect(),
                });
            }

            if !lib.playlists.is_empty() {
                shelves.push(HomeShelf {
                    title: "Your Playlists".into(),
                    subtitle: Some("Synced from your Google account".into()),
                    items: lib.playlists.iter().take(12).cloned().collect(),
                });
            }

            if !lib.liked_tracks.is_empty() {
                shelves.push(HomeShelf {
                    title: "From Your Liked Songs".into(),
                    subtitle: Some("Your favorites on YouTube Music".into()),
                    items: lib
                        .liked_tracks
                        .iter()
                        .take(12)
                        .map(track_to_shelf_item)
                        .collect(),
                });
            }

            if let Ok(tv_val) = tv_music {
                let mut rec_tracks = Vec::new();
                extract_tv_tracks(&tv_val, &mut rec_tracks, 12);
                if !rec_tracks.is_empty() {
                    shelves.push(HomeShelf {
                        title: "Recommended For You".into(),
                        subtitle: Some("YouTube Music picks".into()),
                        items: rec_tracks.iter().map(track_to_shelf_item).collect(),
                    });
                }
            }
        }
    } else if !local_recent.is_empty() {
        shelves.push(HomeShelf {
            title: "Listen Again".into(),
            subtitle: Some("Recently played in Bragi".into()),
            items: local_recent
                .iter()
                .take(12)
                .map(track_to_shelf_item)
                .collect(),
        });
    }

    if let Ok(Ok(mut ytm_shelves)) = pub_home_res {
        for s in ytm_shelves.drain(..) {
            if !shelves
                .iter()
                .any(|existing| existing.title.eq_ignore_ascii_case(&s.title))
            {
                shelves.push(s);
            }
        }
    }

    append_charts_and_new_releases(&mut shelves, charts_res, albums_res);
    shelves
}

fn append_charts_and_new_releases(
    shelves: &mut Vec<HomeShelf>,
    charts_res: Result<
        Result<rustypipe::model::MusicCharts, rustypipe::error::Error>,
        tokio::time::error::Elapsed,
    >,
    albums_res: Result<
        Result<Vec<rustypipe::model::AlbumItem>, rustypipe::error::Error>,
        tokio::time::error::Elapsed,
    >,
) {
    if let Ok(Ok(charts)) = charts_res {
        if !charts.top_tracks.is_empty() {
            shelves.push(HomeShelf {
                title: "Top Songs".into(),
                subtitle: Some("Popular on YouTube Music".into()),
                items: charts
                    .top_tracks
                    .iter()
                    .take(12)
                    .map(|t| track_to_shelf_item(&map_rp_track(t)))
                    .collect(),
            });
        }
        if !charts.trending_tracks.is_empty() {
            shelves.push(HomeShelf {
                title: "Trending Now".into(),
                subtitle: Some("Rising tracks".into()),
                items: charts
                    .trending_tracks
                    .iter()
                    .take(12)
                    .map(|t| track_to_shelf_item(&map_rp_track(t)))
                    .collect(),
            });
        }
    }

    if let Ok(Ok(albums)) = albums_res {
        if !albums.is_empty() {
            shelves.push(HomeShelf {
                title: "New Releases".into(),
                subtitle: Some("Fresh albums & singles".into()),
                items: albums
                    .iter()
                    .take(12)
                    .map(|a| ShelfItem {
                        id: a.id.clone(),
                        title: a.name.clone(),
                        subtitle: a
                            .artists
                            .iter()
                            .map(|ar| ar.name.as_str())
                            .collect::<Vec<_>>()
                            .join(", "),
                        thumbnail_url: best_thumbnail(&a.cover),
                        kind: "album".into(),
                        video_id: None,
                        duration_secs: None,
                        artist_id: a.artists.first().and_then(|ar| ar.id.clone()),
                    })
                    .collect(),
            });
        }
    }
}

async fn fetch_web_remix_home(
    http: &Client,
    cookie: Option<&str>,
    dnt_cfg: &DoNotTrackConfig,
    dnt_guard: &DoNotTrackGuard,
) -> Result<Vec<HomeShelf>, String> {
    let json = web_remix_browse(
        http,
        cookie,
        Some("FEmusic_home"),
        None,
        Some(dnt_cfg),
        Some(dnt_guard),
    )
    .await?;

    let sections = json
        .pointer("/contents/singleColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "missing home sections".to_string())?;

    let mut shelves = Vec::new();
    for section in sections {
        let Some(carousel) = section
            .get("musicCarouselShelfRenderer")
            .or_else(|| section.get("musicImmersiveCarouselShelfRenderer"))
        else {
            continue;
        };

        let title = carousel
            .pointer("/header/musicCarouselShelfBasicHeaderRenderer/title/runs/0/text")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if title.is_empty() {
            continue;
        }
        let subtitle = carousel
            .pointer("/header/musicCarouselShelfBasicHeaderRenderer/strapline/runs/0/text")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());

        let Some(contents) = carousel.get("contents").and_then(|v| v.as_array()) else {
            continue;
        };

        let mut items = Vec::new();
        for entry in contents {
            if let Some(card) = entry.get("musicTwoRowItemRenderer") {
                let item_title = card
                    .pointer("/title/runs/0/text")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let sub_runs = card.pointer("/subtitle/runs").and_then(|v| v.as_array());
                let item_sub = sub_runs
                    .map(|runs| {
                        runs.iter()
                            .filter_map(|r| r.get("text").and_then(|t| t.as_str()))
                            .collect::<String>()
                    })
                    .unwrap_or_default();
                let sub_artist_id = extract_artist_id_from_runs(sub_runs.map(Vec::as_slice));
                let thumb = best_json_thumbnail(
                    card.pointer("/thumbnailRenderer/musicThumbnailRenderer/thumbnail/thumbnails")
                        .unwrap_or(&Value::Null),
                );

                if let Some(vid) = card
                    .pointer("/navigationEndpoint/watchEndpoint/videoId")
                    .and_then(|v| v.as_str())
                {
                    let clean_sub = clean_ytm_track_subtitle(&item_sub);
                    items.push(ShelfItem {
                        id: vid.to_string(),
                        title: item_title,
                        subtitle: clean_sub,
                        thumbnail_url: thumb,
                        kind: "track".into(),
                        video_id: Some(vid.to_string()),
                        duration_secs: None,
                        artist_id: sub_artist_id,
                    });
                } else if let Some(browse_id) = card
                    .pointer("/navigationEndpoint/browseEndpoint/browseId")
                    .and_then(|v| v.as_str())
                {
                    let kind = if browse_id.starts_with("MPREb") || browse_id.starts_with("OLAK") {
                        "album"
                    } else if browse_id.starts_with("UC") {
                        "artist"
                    } else {
                        "playlist"
                    };
                    let item_artist_id = if kind == "artist" {
                        Some(browse_id.to_string())
                    } else {
                        sub_artist_id
                    };
                    items.push(ShelfItem {
                        id: browse_id.to_string(),
                        title: item_title,
                        subtitle: if kind == "album" {
                            clean_ytm_track_subtitle(&item_sub)
                        } else {
                            item_sub
                        },
                        thumbnail_url: thumb,
                        kind: kind.into(),
                        video_id: None,
                        duration_secs: None,
                        artist_id: item_artist_id,
                    });
                }
            } else if let Some(row) = entry.get("musicResponsiveListItemRenderer") {
                let vid = row
                    .pointer("/playlistItemData/videoId")
                    .or_else(|| row.pointer("/overlay/musicItemThumbnailOverlayRenderer/content/musicPlayButtonRenderer/playNavigationEndpoint/watchEndpoint/videoId"))
                    .and_then(|v| v.as_str());
                let Some(video_id) = vid else {
                    continue;
                };
                let item_title = row
                    .pointer(
                        "/flexColumns/0/musicResponsiveListItemFlexColumnRenderer/text/runs/0/text",
                    )
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let sub_runs = row
                    .pointer("/flexColumns/1/musicResponsiveListItemFlexColumnRenderer/text/runs")
                    .and_then(|v| v.as_array());
                let raw_sub = sub_runs
                    .map(|runs| {
                        runs.iter()
                            .filter_map(|r| r.get("text").and_then(|t| t.as_str()))
                            .collect::<String>()
                    })
                    .unwrap_or_default();
                let clean_sub = clean_ytm_track_subtitle(&raw_sub);
                let row_artist_id = extract_artist_id_from_runs(sub_runs.map(Vec::as_slice));
                let thumb = best_json_thumbnail(
                    row.pointer("/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails")
                        .unwrap_or(&Value::Null),
                );

                if !item_title.is_empty() {
                    items.push(ShelfItem {
                        id: video_id.to_string(),
                        title: item_title,
                        subtitle: clean_sub,
                        thumbnail_url: thumb,
                        kind: "track".into(),
                        video_id: Some(video_id.to_string()),
                        duration_secs: None,
                        artist_id: row_artist_id,
                    });
                }
            }
        }

        if !items.is_empty() {
            shelves.push(HomeShelf {
                title,
                subtitle,
                items,
            });
        }
    }

    Ok(shelves)
}

struct OauthLibraryParts {
    liked_tracks: Vec<TrackItem>,
    playlists: Vec<ShelfItem>,
    history: Vec<TrackItem>,
    diagnostics: Vec<String>,
}

/// Dual-path OAuth library sync (`TVHTML5` InnerTube + YouTube Data API v3)
/// so signed-in users get their real Liked Songs, Saved Playlists (including private), and History.
async fn fetch_oauth_library_parts(http: &Client, access_token: &str) -> OauthLibraryParts {
    let (tv_lm, tv_ll, tv_lib, tv_hist, api_pl, api_lm, api_liked) = tokio::join!(
        tv_browse(http, access_token, "VLLM"),
        tv_browse(http, access_token, "VLLL"),
        tv_browse(http, access_token, "FElibrary"),
        tv_browse(http, access_token, "FEhistory"),
        fetch_data_api_playlists(http, access_token),
        fetch_data_api_playlist_tracks(http, access_token, "LM"),
        fetch_data_api_liked_videos(http, access_token),
    );

    let mut diagnostics = Vec::new();

    // 1. Liked Songs (prefer YTM Liked Music LM via TVHTML5 or Data API, fallback to LL / myRating=like)
    let mut liked_tracks = Vec::new();
    if let Ok(val) = tv_lm {
        extract_tv_tracks(&val, &mut liked_tracks, 50);
    }
    if liked_tracks.is_empty() {
        if let Ok(tracks) = api_lm {
            liked_tracks = tracks;
        }
    }
    if liked_tracks.is_empty() {
        if let Ok(val) = tv_ll {
            extract_tv_tracks(&val, &mut liked_tracks, 50);
        }
    }
    if liked_tracks.is_empty() {
        match api_liked {
            Ok(tracks) => liked_tracks = tracks,
            Err(e) => diagnostics.push(format!("Liked songs: {e}")),
        }
    }

    // 2. Saved Playlists (merge Data API v3 mine=true + TVHTML5 FElibrary)
    let mut playlists = Vec::new();
    match api_pl {
        Ok(list) => playlists.extend(list),
        Err(e) => diagnostics.push(format!("Playlists API: {e}")),
    }
    if let Ok(val) = tv_lib {
        extract_tv_playlists(&val, &mut playlists, 50);
    }

    // 3. Listening History (TVHTML5 FEhistory)
    let mut history = Vec::new();
    match tv_hist {
        Ok(val) => extract_tv_tracks(&val, &mut history, 40),
        Err(e) => diagnostics.push(format!("History: {e}")),
    }

    OauthLibraryParts {
        liked_tracks,
        playlists,
        history,
        diagnostics,
    }
}

pub async fn search_tracks(rp: &RustyPipe, query: &str) -> Result<Vec<TrackItem>, String> {
    let q = rp.query();
    let res = timeout(Duration::from_secs(8), q.music_search_tracks(query))
        .await
        .map_err(|_| "Search timed out".to_string())?
        .map_err(|e| format!("Search failed: {e}"))?;
    Ok(res.items.items.iter().map(map_rp_track).collect())
}

pub async fn search_collections(rp: &RustyPipe, query: &str) -> Result<Vec<ShelfItem>, String> {
    let q = rp.query();
    let (artists_res, albums_res, playlists_res) = tokio::join!(
        timeout(Duration::from_secs(7), q.music_search_artists(query)),
        timeout(Duration::from_secs(7), q.music_search_albums(query)),
        timeout(
            Duration::from_secs(7),
            q.music_search_playlists(query, true)
        ),
    );

    let mut items = Vec::new();
    if let Ok(Ok(artists)) = artists_res {
        for ar in artists.items.items.iter().take(6) {
            items.push(ShelfItem {
                id: ar.id.clone(),
                title: ar.name.clone(),
                subtitle: "Artist".into(),
                thumbnail_url: best_thumbnail(&ar.avatar),
                kind: "artist".into(),
                video_id: None,
                duration_secs: None,
                artist_id: Some(ar.id.clone()),
            });
        }
    }
    if let Ok(Ok(albums)) = albums_res {
        for a in albums.items.items.iter().take(6) {
            items.push(ShelfItem {
                id: a.id.clone(),
                title: a.name.clone(),
                subtitle: a
                    .artists
                    .iter()
                    .map(|ar| ar.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
                thumbnail_url: best_thumbnail(&a.cover),
                kind: "album".into(),
                video_id: None,
                duration_secs: None,
                artist_id: a.artists.first().and_then(|ar| ar.id.clone()),
            });
        }
    }
    if let Ok(Ok(playlists)) = playlists_res {
        for p in playlists.items.items.iter().take(6) {
            items.push(ShelfItem {
                id: p.id.clone(),
                title: p.name.clone(),
                subtitle: p
                    .channel
                    .as_ref()
                    .map(|c| c.name.clone())
                    .unwrap_or_else(|| "Playlist".into()),
                thumbnail_url: best_thumbnail(&p.thumbnail),
                kind: "playlist".into(),
                video_id: None,
                duration_secs: None,
                artist_id: None,
            });
        }
    }
    Ok(items)
}

type CollectionExtras = (
    Option<String>,
    Option<u64>,
    Vec<ShelfItem>,
    Vec<ShelfItem>,
    Vec<ShelfItem>,
    Vec<ShelfItem>,
);

fn empty_collection_extras() -> CollectionExtras {
    (None, None, Vec::new(), Vec::new(), Vec::new(), Vec::new())
}

async fn fetch_web_remix_album_fallback(
    http: &Client,
    ytm_cookie: Option<&str>,
    id: &str,
) -> Result<CollectionDetail, String> {
    let val = web_remix_browse(http, ytm_cookie, Some(id), None, None, None).await?;
    let header = val
        .pointer("/contents/twoColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents/0/musicResponsiveHeaderRenderer")
        .or_else(|| val.pointer("/header/musicDetailHeaderRenderer"));

    let title = header
        .and_then(|h| h.pointer("/title/runs/0/text"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Album")
        .to_string();

    let subtitle_raw = header
        .and_then(|h| {
            h.pointer("/straplineTextOne")
                .or_else(|| h.pointer("/subtitle"))
        })
        .map(|v| extract_text(Some(v)))
        .unwrap_or_default();
    let subtitle = clean_ytm_track_subtitle(&subtitle_raw);

    let header_thumb = header
        .and_then(|h| {
            h.pointer("/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails")
                .or_else(|| {
                    h.pointer("/thumbnail/croppedSquareThumbnailRenderer/thumbnail/thumbnails")
                })
        })
        .map(best_json_thumbnail)
        .unwrap_or_default();

    let mut tracks = Vec::new();
    extract_web_remix_tracks(&val, &mut tracks, 120);
    // Album rows often omit the album artist on each track; backfill cleanly
    let fallback_artist = if subtitle.is_empty() {
        "YouTube Music".to_string()
    } else {
        subtitle.clone()
    };
    let thumb = if header_thumb.is_empty() {
        tracks
            .first()
            .map(|t| t.thumbnail_url.clone())
            .unwrap_or_default()
    } else {
        header_thumb
    };
    for t in &mut tracks {
        if t.artist == "YouTube Music" || t.artist.is_empty() {
            t.artist = fallback_artist.clone();
        }
        if t.album.is_none() {
            t.album = Some(title.clone());
        }
        if t.thumbnail_url.is_empty() {
            t.thumbnail_url = thumb.clone();
        }
    }

    if tracks.is_empty() && title == "Album" {
        return Err("Failed to load album.".into());
    }

    let (description, subscriber_count, albums, singles, playlists, similar_artists) =
        empty_collection_extras();
    Ok(CollectionDetail {
        id: id.to_string(),
        title,
        subtitle: if subtitle.is_empty() {
            "Album".into()
        } else {
            subtitle
        },
        thumbnail_url: thumb,
        kind: "album".into(),
        tracks,
        description,
        subscriber_count,
        albums,
        singles,
        playlists,
        similar_artists,
    })
}

pub async fn get_collection(
    http: &Client,
    rp: &RustyPipe,
    is_logged_in: bool,
    ytm_cookie: Option<&str>,
    id: &str,
    kind: &str,
) -> Result<CollectionDetail, String> {
    match kind {
        "album" => {
            let q = rp.query();
            if let Ok(Ok(album)) = timeout(Duration::from_secs(7), q.music_album(id)).await {
                if !album.tracks.is_empty() || !album.name.is_empty() {
                    let subtitle = album
                        .artists
                        .iter()
                        .map(|a| a.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ");
                    let cover = best_thumbnail(&album.cover);
                    let mut tracks: Vec<TrackItem> =
                        album.tracks.iter().map(map_rp_track).collect();
                    for t in &mut tracks {
                        if t.thumbnail_url.is_empty() {
                            t.thumbnail_url = cover.clone();
                        }
                        if t.album.is_none() {
                            t.album = Some(album.name.clone());
                        }
                    }
                    let (
                        description,
                        subscriber_count,
                        albums,
                        singles,
                        playlists,
                        similar_artists,
                    ) = empty_collection_extras();
                    return Ok(CollectionDetail {
                        id: album.id,
                        title: album.name,
                        subtitle,
                        thumbnail_url: cover,
                        kind: "album".into(),
                        tracks,
                        description,
                        subscriber_count,
                        albums,
                        singles,
                        playlists,
                        similar_artists,
                    });
                }
            }

            // Fast WEB_REMIX fallback for albums RustyPipe times out or fails to parse
            fetch_web_remix_album_fallback(http, ytm_cookie, id).await
        }
        "artist" => {
            let q = rp.query();
            if let Ok(Ok(artist)) = timeout(Duration::from_secs(8), q.music_artist(id, true)).await
            {
                // 1. Fetch full clean audio-only Top Songs playlist when available (50-100+ songs with durations!)
                let mut full_tracks: Vec<TrackItem> = Vec::new();
                if let Some(ref pl_id) = artist.tracks_playlist_id {
                    let clean_pl = pl_id.strip_prefix("VL").unwrap_or(pl_id);
                    if let Some(cookie) = ytm_cookie {
                        if let Ok(Ok((_, _, fetched))) = timeout(
                            Duration::from_secs(6),
                            fetch_web_remix_paginated_tracks(
                                http,
                                cookie,
                                &format!("VL{clean_pl}"),
                                2,
                                100,
                            ),
                        )
                        .await
                        {
                            full_tracks = fetched;
                        }
                    }
                    if full_tracks.is_empty() {
                        if let Ok(Ok(mut pl)) =
                            timeout(Duration::from_secs(6), q.music_playlist(clean_pl)).await
                        {
                            let _ = timeout(Duration::from_secs(4), pl.tracks.extend_pages(&q, 1))
                                .await;
                            full_tracks = pl.tracks.items.iter().map(map_rp_track).collect();
                        }
                    }
                }

                // 2. Fallback / supplement with audio-only overview tracks (exclude TrackType::Video music videos!)
                let audio_overview: Vec<TrackItem> = artist
                    .tracks
                    .iter()
                    .filter(|t| t.track_type == TrackType::Track)
                    .map(map_rp_track)
                    .collect();

                let raw_tracks = if !full_tracks.is_empty() {
                    full_tracks
                } else if !audio_overview.is_empty() {
                    audio_overview
                } else {
                    artist.tracks.iter().map(map_rp_track).collect()
                };
                let tracks = dedupe_artist_tracks(raw_tracks);

                // 3. Split discography cleanly into Albums vs Singles & EPs
                let mut albums = Vec::new();
                let mut singles = Vec::new();
                for a in &artist.albums {
                    let type_label = match a.album_type {
                        AlbumType::Album => "Album",
                        AlbumType::Ep => "EP",
                        AlbumType::Single => "Single",
                        _ => "Release",
                    };
                    let sub = match a.year {
                        Some(yr) => format!("{type_label} · {yr}"),
                        None => type_label.to_string(),
                    };
                    let item = ShelfItem {
                        id: a.id.clone(),
                        title: a.name.clone(),
                        subtitle: sub,
                        thumbnail_url: best_thumbnail(&a.cover),
                        kind: "album".into(),
                        video_id: None,
                        duration_secs: None,
                        artist_id: Some(artist.id.clone()),
                    };
                    if a.album_type == AlbumType::Album {
                        albums.push(item);
                    } else {
                        singles.push(item);
                    }
                }

                let playlists: Vec<ShelfItem> = artist
                    .playlists
                    .iter()
                    .map(|p| ShelfItem {
                        id: p.id.clone(),
                        title: p.name.clone(),
                        subtitle: p
                            .channel
                            .as_ref()
                            .map(|c| c.name.clone())
                            .unwrap_or_else(|| "Playlist".into()),
                        thumbnail_url: best_thumbnail(&p.thumbnail),
                        kind: "playlist".into(),
                        video_id: None,
                        duration_secs: None,
                        artist_id: None,
                    })
                    .collect();

                let similar_artists: Vec<ShelfItem> = artist
                    .similar_artists
                    .iter()
                    .map(|ar| ShelfItem {
                        id: ar.id.clone(),
                        title: ar.name.clone(),
                        subtitle: "Artist".into(),
                        thumbnail_url: best_thumbnail(&ar.avatar),
                        kind: "artist".into(),
                        video_id: None,
                        duration_secs: None,
                        artist_id: Some(ar.id.clone()),
                    })
                    .collect();

                let header_thumb = best_thumbnail(&artist.header_image);
                let thumbnail_url = if header_thumb.is_empty() {
                    tracks
                        .first()
                        .map(|t| t.thumbnail_url.clone())
                        .unwrap_or_default()
                } else {
                    header_thumb
                };

                if !tracks.is_empty() || !albums.is_empty() || !artist.name.is_empty() {
                    return Ok(CollectionDetail {
                        id: artist.id,
                        title: artist.name,
                        subtitle: String::new(),
                        thumbnail_url,
                        kind: "artist".into(),
                        tracks,
                        description: artist.description.filter(|d| !d.trim().is_empty()),
                        subscriber_count: artist.subscriber_count,
                        albums,
                        singles,
                        playlists,
                        similar_artists,
                    });
                }
            }

            // Fallback: direct WEB_REMIX browse for artist channel pages
            if is_valid_youtube_id(id) {
                if let Ok(val) =
                    web_remix_browse(http, ytm_cookie, Some(id), None, None, None).await
                {
                    let title = val
                        .pointer("/header/musicImmersiveHeaderRenderer/title/runs/0/text")
                        .or_else(|| {
                            val.pointer("/header/musicVisualHeaderRenderer/title/runs/0/text")
                        })
                        .or_else(|| {
                            val.pointer("/header/musicDetailHeaderRenderer/title/runs/0/text")
                        })
                        .and_then(|v| v.as_str())
                        .unwrap_or("Artist")
                        .to_string();
                    let header_thumb = val
                        .pointer("/header/musicImmersiveHeaderRenderer/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails")
                        .or_else(|| {
                            val.pointer("/header/musicVisualHeaderRenderer/foregroundThumbnail/musicThumbnailRenderer/thumbnail/thumbnails")
                        })
                        .or_else(|| {
                            val.pointer("/header/musicVisualHeaderRenderer/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails")
                        })
                        .map(best_json_thumbnail)
                        .unwrap_or_default();
                    let mut raw_tracks = Vec::new();
                    extract_web_remix_tracks(&val, &mut raw_tracks, 50);
                    let tracks = dedupe_artist_tracks(raw_tracks);
                    let thumbnail_url = if header_thumb.is_empty() {
                        tracks
                            .first()
                            .map(|t| t.thumbnail_url.clone())
                            .unwrap_or_default()
                    } else {
                        header_thumb
                    };
                    if !tracks.is_empty() || title != "Artist" {
                        let (
                            description,
                            subscriber_count,
                            albums,
                            singles,
                            playlists,
                            similar_artists,
                        ) = empty_collection_extras();
                        return Ok(CollectionDetail {
                            id: id.to_string(),
                            title,
                            subtitle: String::new(),
                            thumbnail_url,
                            kind: "artist".into(),
                            tracks,
                            description,
                            subscriber_count,
                            albums,
                            singles,
                            playlists,
                            similar_artists,
                        });
                    }
                }
            }

            Err("Failed to load artist.".into())
        }
        _ => {
            let clean_id = id.strip_prefix("VL").unwrap_or(id);

            // 1. Authenticated WEB_REMIX direct playlist fetch (handles private, unlisted, and large playlists!)
            if let Some(cookie) = ytm_cookie {
                let browse_id = format!("VL{clean_id}");
                if let Ok(Ok((title_opt, thumb_opt, tracks))) = timeout(
                    Duration::from_secs(9),
                    fetch_web_remix_paginated_tracks(http, cookie, &browse_id, 6, 500),
                )
                .await
                {
                    if !tracks.is_empty() {
                        let thumb = thumb_opt
                            .or_else(|| tracks.first().map(|t| t.thumbnail_url.clone()))
                            .unwrap_or_default();
                        let (
                            description,
                            subscriber_count,
                            albums,
                            singles,
                            playlists,
                            similar_artists,
                        ) = empty_collection_extras();
                        return Ok(CollectionDetail {
                            id: clean_id.to_string(),
                            title: title_opt.unwrap_or_else(|| {
                                if clean_id == "LM" {
                                    "Liked Music".into()
                                } else {
                                    "Playlist".into()
                                }
                            }),
                            subtitle: format!("{} tracks · YouTube Music", tracks.len()),
                            thumbnail_url: thumb,
                            kind: "playlist".into(),
                            tracks,
                            description,
                            subscriber_count,
                            albums,
                            singles,
                            playlists,
                            similar_artists,
                        });
                    }
                }
            }

            // 2. Public playlist via RustyPipe
            let q = rp.query();
            if let Ok(Ok(pl)) = timeout(Duration::from_secs(8), q.music_playlist(clean_id)).await {
                if !pl.tracks.items.is_empty() {
                    let subtitle = pl
                        .channel
                        .as_ref()
                        .map(|c| c.name.clone())
                        .unwrap_or_else(|| "Playlist".into());
                    let (
                        description,
                        subscriber_count,
                        albums,
                        singles,
                        playlists,
                        similar_artists,
                    ) = empty_collection_extras();
                    return Ok(CollectionDetail {
                        id: pl.id,
                        title: pl.name,
                        subtitle,
                        thumbnail_url: best_thumbnail(&pl.thumbnail),
                        kind: "playlist".into(),
                        tracks: pl.tracks.items.iter().map(map_rp_track).collect(),
                        description,
                        subscriber_count,
                        albums,
                        singles,
                        playlists,
                        similar_artists,
                    });
                }
            }

            // 3. Legacy OAuth fallback (Data API v3 + TVHTML5)
            if is_logged_in {
                if let Ok(token) = rp.user_auth_access_token().await {
                    let mut tracks = fetch_data_api_playlist_tracks(http, &token, clean_id)
                        .await
                        .unwrap_or_default();

                    if tracks.is_empty() {
                        let browse_id = format!("VL{clean_id}");
                        if let Ok(val) = tv_browse(http, &token, &browse_id).await {
                            extract_tv_tracks(&val, &mut tracks, 100);
                        }
                    }

                    if !tracks.is_empty() {
                        let thumb = tracks
                            .first()
                            .map(|t| t.thumbnail_url.clone())
                            .unwrap_or_default();
                        let (
                            description,
                            subscriber_count,
                            albums,
                            singles,
                            playlists,
                            similar_artists,
                        ) = empty_collection_extras();
                        return Ok(CollectionDetail {
                            id: clean_id.to_string(),
                            title: if clean_id == "LM" {
                                "Liked Music".into()
                            } else {
                                "Playlist".into()
                            },
                            subtitle: format!("{} tracks · Synced via Google OAuth", tracks.len()),
                            thumbnail_url: thumb,
                            kind: "playlist".into(),
                            tracks,
                            description,
                            subscriber_count,
                            albums,
                            singles,
                            playlists,
                            similar_artists,
                        });
                    }
                }
            }

            Err("Failed to load playlist. Make sure you are signed in if this is a private playlist.".into())
        }
    }
}

/// Strip YouTube Music card type prefixes ("Song • ", "Video • ") and trailing view/play counts.
pub fn clean_ytm_track_subtitle(raw: &str) -> String {
    let mut parts: Vec<&str> = raw
        .split(['•', '·'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();

    while let Some(&first) = parts.first() {
        let lower = first.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "song" | "video" | "single" | "episode" | "track" | "album" | "ep"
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
            && !lower.ends_with(" subscribers")
            && !lower.ends_with(" monthly audience")
            && !lower.ends_with(" listeners")
            && !(p.len() == 4 && p.chars().all(|c| c.is_ascii_digit()))
    });

    if parts.is_empty() {
        raw.trim().to_string()
    } else {
        parts.join(" • ")
    }
}

/// Extract `playlistPanelVideoRenderer` tracks from a `music.youtube.com/youtubei/v1/next` Radio response.
pub fn extract_next_radio_tracks(val: &Value, out: &mut Vec<TrackItem>, limit: usize) {
    if out.len() >= limit {
        return;
    }
    match val {
        Value::Object(map) => {
            if let Some(item) = map.get("playlistPanelVideoRenderer") {
                if let Some(vid) = item.get("videoId").and_then(|v| v.as_str()) {
                    let title = extract_text(item.get("title"));
                    let byline_val = item
                        .get("shortBylineText")
                        .or_else(|| item.get("longBylineText"));
                    let byline = extract_text(byline_val);
                    let artist = clean_ytm_track_subtitle(&byline);
                    let artist_id = extract_artist_id_from_runs(
                        byline_val
                            .and_then(|v| v.get("runs"))
                            .and_then(|r| r.as_array())
                            .map(Vec::as_slice),
                    );
                    let dur_text = extract_text(item.get("lengthText"));
                    let thumb = best_json_thumbnail(
                        item.pointer("/thumbnail/thumbnails")
                            .unwrap_or(&Value::Null),
                    );
                    if !vid.is_empty()
                        && !title.is_empty()
                        && !out.iter().any(|t| t.video_id == vid)
                    {
                        out.push(TrackItem {
                            video_id: vid.to_string(),
                            title,
                            artist: if artist.is_empty() {
                                "YouTube Music".into()
                            } else {
                                artist
                            },
                            artist_id,
                            album: None,
                            album_id: None,
                            duration_secs: parse_duration_text(&dur_text),
                            thumbnail_url: if thumb.is_empty() {
                                format!("https://i.ytimg.com/vi/{vid}/hqdefault.jpg")
                            } else {
                                thumb
                            },
                        });
                        return;
                    }
                }
            }
            for child in map.values() {
                if out.len() >= limit {
                    break;
                }
                extract_next_radio_tracks(child, out, limit);
            }
        }
        Value::Array(arr) => {
            for entry in arr {
                if out.len() >= limit {
                    break;
                }
                extract_next_radio_tracks(entry, out, limit);
            }
        }
        _ => {}
    }
}

/// Fetch YouTube Music Up Next Autoplay Radio (`RDAMVM{video_id}`) using direct `WEB_REMIX /next`
/// (personalized when signed in!) with RustyPipe fallback.
pub async fn fetch_radio_up_next(
    http: &Client,
    rp: &RustyPipe,
    ytm_cookie: Option<&str>,
    video_id: &str,
) -> Vec<TrackItem> {
    if is_valid_youtube_id(video_id) {
        let body = json!({
            "videoId": video_id,
            "playlistId": format!("RDAMVM{video_id}"),
            "enablePersistentPlaylistPanel": true,
            "isAudioOnly": true,
            "tunerSettingValue": "AUTOMIX_SETTING_NORMAL",
            "context": {
                "client": {
                    "clientName": "WEB_REMIX",
                    "clientVersion": YTM_WEB_CLIENT_VERSION,
                    "hl": "en",
                    "gl": "US"
                }
            }
        });

        let mut req = http.post(YTM_NEXT_URL);
        if let Some(cookie) = ytm_cookie {
            if let Ok(headers) = build_web_remix_auth_headers(cookie) {
                req = req.headers(headers);
            }
        } else {
            req = req
                .header("Origin", "https://music.youtube.com")
                .header("Referer", "https://music.youtube.com/")
                .header("X-YouTube-Client-Name", "67")
                .header("X-YouTube-Client-Version", YTM_WEB_CLIENT_VERSION)
                .header("Cookie", "SOCS=CAI");
        }

        if let Ok(resp) = req
            .json(&body)
            .timeout(std::time::Duration::from_secs(10))
            .send()
            .await
        {
            if resp.status().is_success() {
                if let Ok(val) = resp.json::<Value>().await {
                    let mut tracks = Vec::new();
                    extract_next_radio_tracks(&val, &mut tracks, 28);
                    tracks.retain(|t| t.video_id != video_id);
                    if !tracks.is_empty() {
                        return tracks;
                    }
                }
            }
        }
    }

    match rp.query().music_radio_track(video_id).await {
        Ok(pl) => pl
            .items
            .iter()
            .filter(|t| t.id != video_id)
            .take(25)
            .map(map_rp_track)
            .collect(),
        Err(_) => Vec::new(),
    }
}

pub async fn fetch_library(
    http: &Client,
    rp: &RustyPipe,
    is_logged_in: bool,
    ytm_cookie: Option<&str>,
    local_recent: Vec<TrackItem>,
) -> LibraryData {
    if !is_logged_in && ytm_cookie.is_none() {
        return LibraryData {
            liked_tracks: Vec::new(),
            playlists: Vec::new(),
            history: Vec::new(),
            local_recent,
            sync_notice: None,
        };
    }

    // Primary path: Direct music.youtube.com (WEB_REMIX) API with SAPISIDHASH cookie
    if let Some(cookie) = ytm_cookie {
        let (liked_res, playlists_res, history_res) = tokio::join!(
            fetch_web_remix_paginated_tracks(http, cookie, "VLLM", 10, 1000),
            fetch_web_remix_saved_playlists(http, cookie, 4, 200),
            fetch_web_remix_paginated_tracks(http, cookie, "FEmusic_history", 3, 120),
        );

        let mut liked_tracks = liked_res.map(|(_, _, t)| t).unwrap_or_default();
        if liked_tracks.is_empty() {
            if let Ok(mut pl) = rp.query().music_liked_tracks().await {
                let _ = pl.tracks.extend_pages(&rp.query(), 10).await;
                liked_tracks = pl.tracks.items.iter().map(map_rp_track).collect();
            }
        }

        let mut playlists = playlists_res.unwrap_or_default();
        if playlists.is_empty() {
            if let Ok(mut saved) = rp.query().music_saved_playlists().await {
                let _ = saved.extend_pages(&rp.query(), 4).await;
                playlists = saved
                    .items
                    .iter()
                    .map(|p| ShelfItem {
                        id: p.id.clone(),
                        title: p.name.clone(),
                        subtitle: p
                            .track_count
                            .map(|c| format!("{c} tracks"))
                            .unwrap_or_else(|| "Playlist".into()),
                        thumbnail_url: best_thumbnail(&p.thumbnail),
                        kind: "playlist".into(),
                        video_id: None,
                        duration_secs: None,
                        artist_id: None,
                    })
                    .collect();
            }
        }

        let mut history = history_res.map(|(_, _, t)| t).unwrap_or_default();
        if history.is_empty() {
            if let Ok(hist) = rp.query().music_history().await {
                history = hist.items.iter().map(|h| map_rp_track(&h.item)).collect();
            }
        }

        let sync_notice = if liked_tracks.is_empty() && playlists.is_empty() && history.is_empty() {
            Some("No YouTube Music playlists, liked songs, or history items were returned. If your session expired, try signing out and signing in again.".into())
        } else {
            None
        };

        return LibraryData {
            liked_tracks,
            playlists,
            history,
            local_recent,
            sync_notice,
        };
    }

    // Legacy OAuth fallback path
    let token = match rp.user_auth_access_token().await {
        Ok(t) => t,
        Err(e) => {
            return LibraryData {
                liked_tracks: Vec::new(),
                playlists: Vec::new(),
                history: Vec::new(),
                local_recent,
                sync_notice: Some(format!(
                    "Session could not be refreshed ({e}). Sign out and sign in with YouTube Music for full library sync."
                )),
            };
        }
    };

    let parts = fetch_oauth_library_parts(http, &token).await;

    let sync_notice = if parts.liked_tracks.is_empty()
        && parts.playlists.is_empty()
        && parts.history.is_empty()
    {
        let detail = if parts.diagnostics.is_empty() {
            "No playlists, liked songs, or history items were returned for this Google account."
                .into()
        } else {
            format!(
                "Google restricted OAuth library sync for this account ({}). Sign out and sign in with YouTube Music for direct sync.",
                parts.diagnostics.join(" · ")
            )
        };
        Some(detail)
    } else {
        Some("Using legacy Google OAuth sync. Sign out and sign in with YouTube Music to sync your exact Liked Songs, real account name, and personalized Home.".into())
    };

    LibraryData {
        liked_tracks: parts.liked_tracks,
        playlists: parts.playlists,
        history: parts.history,
        local_recent,
        sync_notice,
    }
}

#[derive(Clone, Copy)]
enum InnertubePlayerClient {
    VisionOs,
    VisionOsLegacy,
    AndroidVr,
    Ios,
}

async fn resolve_via_innertube_client(
    http: &Client,
    video_id: &str,
    client_kind: InnertubePlayerClient,
    visitor_data: Option<&str>,
) -> Result<Vec<ResolvedAudioStream>, String> {
    let (mut client_obj, ua, source_label) = match client_kind {
        InnertubePlayerClient::VisionOs => (
            json!({
                "clientName": "VISIONOS",
                "clientVersion": "1.02",
                "deviceMake": "Apple",
                "deviceModel": "RealityDevice17,1",
                "osName": "visionOS",
                "osVersion": "26.5.23O471",
                "hl": "en",
                "gl": "US"
            }),
            VISIONOS_UA,
            "innertube-visionos",
        ),
        InnertubePlayerClient::VisionOsLegacy => (
            json!({
                "clientName": "VISIONOS",
                "clientVersion": "0.1",
                "deviceMake": "Apple",
                "deviceModel": "RealityDevice14,1",
                "osName": "visionOS",
                "osVersion": "1.3.21O771",
                "hl": "en",
                "gl": "US"
            }),
            VISIONOS_UA,
            "innertube-visionos-legacy",
        ),
        InnertubePlayerClient::AndroidVr => (
            json!({
                "clientName": "ANDROID_VR",
                "clientVersion": "1.65.10",
                "deviceMake": "Oculus",
                "deviceModel": "Quest 3",
                "androidSdkVersion": 32,
                "osName": "Android",
                "osVersion": "12L",
                "hl": "en",
                "gl": "US"
            }),
            ANDROID_VR_UA,
            "innertube-vr",
        ),
        InnertubePlayerClient::Ios => (
            json!({
                "clientName": "IOS",
                "clientVersion": "20.10.4",
                "deviceMake": "Apple",
                "deviceModel": "iPhone16,2",
                "osName": "iPhone",
                "osVersion": "18.3.2.22D82",
                "hl": "en",
                "gl": "US"
            }),
            IOS_UA,
            "innertube-ios",
        ),
    };

    if let Some(vd) = visitor_data {
        client_obj["visitorData"] = json!(vd);
    }

    let body = json!({
        "videoId": video_id,
        "context": { "client": client_obj },
        "contentCheckOk": true,
        "racyCheckOk": true
    });

    let mut req = http
        .post(YT_PLAYER_GAPIS_URL)
        .header(USER_AGENT, ua)
        .json(&body);
    if let Some(vd) = visitor_data {
        req = req.header("X-Goog-Visitor-Id", vd);
    }

    let resp = req
        .timeout(Duration::from_secs(7))
        .send()
        .await
        .map_err(|e| format!("{source_label} network error: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("{source_label} HTTP {}", resp.status()));
    }

    let val: Value = resp
        .json()
        .await
        .map_err(|e| format!("{source_label} json error: {e}"))?;

    let streams = parse_innertube_player_audio_streams(&val, source_label, Some(ua));
    if streams.is_empty() {
        let reason = val
            .pointer("/playabilityStatus/reason")
            .and_then(|v| v.as_str())
            .unwrap_or("no direct audio streams");
        return Err(format!("{source_label}: {reason}"));
    }

    Ok(streams)
}

/// Extract playable Opus and AAC-LC adaptive audio streams from an InnerTube `/player` JSON payload.
pub fn parse_innertube_player_audio_streams(
    val: &Value,
    source_label: &str,
    user_agent: Option<&str>,
) -> Vec<ResolvedAudioStream> {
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

    let mut primary = Vec::new();
    let mut he_aac_fallback = Vec::new();

    for f in formats {
        let Some(url) = f
            .get("url")
            .and_then(|v| v.as_str())
            .filter(|u| !u.is_empty())
        else {
            continue;
        };
        let Some(mime) = f.get("mimeType").and_then(|v| v.as_str()) else {
            continue;
        };
        if !mime.starts_with("audio/") {
            continue;
        }

        let is_opus = mime.contains("opus");
        let is_aac = mime.contains("mp4a");
        if !is_opus && !is_aac {
            continue;
        }
        let is_he_aac = mime.contains("mp4a.40.5");

        let codec_str = if is_opus { "OPUS" } else { "AAC" };
        let avg_br = f
            .get("averageBitrate")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let max_br = f.get("bitrate").and_then(|v| v.as_u64()).unwrap_or(0);
        let bitrate_kbps = ((avg_br.max(max_br) / 1000) as u32).max(32);
        let sample_rate = f
            .get("audioSampleRate")
            .and_then(|v| {
                v.as_str()
                    .and_then(|s| s.parse::<u32>().ok())
                    .or_else(|| v.as_u64().map(|n| n as u32))
            })
            .unwrap_or(if is_opus { 48_000 } else { 44_100 });
        let itag = f.get("itag").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        let content_length = f
            .get("contentLength")
            .and_then(|v| {
                v.as_str()
                    .and_then(|s| s.parse::<u64>().ok())
                    .or_else(|| v.as_u64())
            })
            .unwrap_or(0);
        let format_dur_secs = f
            .get("approxDurationMs")
            .and_then(|v| {
                v.as_str()
                    .and_then(|s| s.parse::<f64>().ok())
                    .or_else(|| v.as_f64())
            })
            .map(|ms| ms / 1000.0)
            .filter(|&secs| secs > 1.0)
            .unwrap_or(video_len_secs);

        let stream = ResolvedAudioStream {
            info: AudioStreamInfo {
                itag,
                codec: codec_str.into(),
                bitrate_kbps,
                sample_rate,
                quality_label: format!("{codec_str} • {bitrate_kbps} kbps"),
                source: source_label.into(),
            },
            url: url.to_string(),
            content_length,
            mime_type: mime.to_string(),
            user_agent: user_agent.map(str::to_string),
            duration_secs: format_dur_secs,
        };

        if is_he_aac {
            he_aac_fallback.push(stream);
        } else {
            primary.push(stream);
        }
    }

    if !primary.is_empty() {
        primary
    } else {
        he_aac_fallback
    }
}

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
            .filter(|u| !u.is_empty())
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
    let Ok(val) = resp.json::<Value>().await else {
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
        let (mut client_obj, ua) = match tier {
            InnertubePlayerClient::VisionOs => (
                json!({
                    "clientName": "VISIONOS",
                    "clientVersion": "1.02",
                    "deviceMake": "Apple",
                    "deviceModel": "RealityDevice17,1",
                    "osName": "visionOS",
                    "osVersion": "26.5.23O471",
                    "hl": "en",
                    "gl": "US"
                }),
                VISIONOS_UA,
            ),
            InnertubePlayerClient::VisionOsLegacy => (
                json!({
                    "clientName": "VISIONOS",
                    "clientVersion": "0.1",
                    "deviceMake": "Apple",
                    "deviceModel": "RealityDevice14,1",
                    "osName": "visionOS",
                    "osVersion": "1.3.21O771",
                    "hl": "en",
                    "gl": "US"
                }),
                VISIONOS_UA,
            ),
            InnertubePlayerClient::AndroidVr => (
                json!({
                    "clientName": "ANDROID_VR",
                    "clientVersion": "1.65.10",
                    "deviceMake": "Oculus",
                    "deviceModel": "Quest 3",
                    "androidSdkVersion": 32,
                    "osName": "Android",
                    "osVersion": "12L",
                    "hl": "en",
                    "gl": "US"
                }),
                ANDROID_VR_UA,
            ),
            InnertubePlayerClient::Ios => (
                json!({
                    "clientName": "IOS",
                    "clientVersion": "20.10.4",
                    "deviceMake": "Apple",
                    "deviceModel": "iPhone16,2",
                    "osName": "iPhone",
                    "osVersion": "18.3.2.22D82",
                    "hl": "en",
                    "gl": "US"
                }),
                IOS_UA,
            ),
        };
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
        let Ok(val) = resp.json::<Value>().await else {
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

/// Pre-flight check on the tail 4 KB of a stream URL to catch YouTube GVS PO-token 403 cutoffs
/// (where byte 0..65535 returns 206 but middle/tail ranges return 403 Forbidden).
async fn verify_stream_tail_playable(http: &Client, stream: &ResolvedAudioStream) -> bool {
    let range_header = if stream.content_length > 4096 {
        let start = stream.content_length - 4096;
        let end = stream.content_length - 1;
        format!("bytes={start}-{end}")
    } else {
        "bytes=0-4095".to_string()
    };

    let mut req = http
        .get(&stream.url)
        .header(RANGE, range_header)
        .timeout(std::time::Duration::from_secs(6));
    if let Some(ref ua) = stream.user_agent {
        req = req.header(USER_AGENT, ua.as_str());
    }

    match req.send().await {
        Ok(resp) => {
            let ok = resp.status().is_success() || resp.status().as_u16() == 206;
            if !ok {
                tracing::warn!(
                    "Stream tail pre-flight rejected ({}) for source={} itag={}",
                    resp.status(),
                    stream.info.source,
                    stream.info.itag
                );
            }
            ok
        }
        Err(e) => {
            tracing::warn!(
                "Stream tail pre-flight network error for source={} itag={}: {e}",
                stream.info.source,
                stream.info.itag
            );
            false
        }
    }
}

async fn select_verified_stream(
    http: &Client,
    mut tier_streams: Vec<ResolvedAudioStream>,
    quality_cfg: &QualityChangerConfig,
) -> Option<(ResolvedAudioStream, Vec<AudioStreamInfo>)> {
    if tier_streams.is_empty() {
        return None;
    }
    tier_streams.sort_by_key(|a| std::cmp::Reverse(a.info.bitrate_kbps));
    let available_infos: Vec<AudioStreamInfo> =
        tier_streams.iter().map(|c| c.info.clone()).collect();

    let primary = pick_preferred_stream(&tier_streams, quality_cfg)?;
    if verify_stream_tail_playable(http, &primary).await {
        return Some((primary, available_infos));
    }

    // If the preferred codec (e.g. Opus) was 403-gated, try the best alternate codec in the same tier
    if let Some(alt) = tier_streams
        .iter()
        .find(|c| !c.info.codec.eq_ignore_ascii_case(&primary.info.codec))
        .cloned()
    {
        if verify_stream_tail_playable(http, &alt).await {
            return Some((alt, available_infos));
        }
    }

    None
}

/// Resolve all adaptive audio streams for `video_id` using a verified multi-tier pure-Rust cascade:
/// 1. Direct InnerTube `VISIONOS` 1.02 + cached `visitorData` (full 206 Opus 48kHz + AAC-LC)
/// 2. Direct InnerTube `VISIONOS` 0.1 fallback
/// 3. Direct InnerTube `ANDROID_VR` 1.65 + `visitorData`
/// 4. Direct InnerTube `IOS` 20.10 + `visitorData`
/// 5. `rustypipe` unauthenticated → authenticated fallback
/// 6. Optional `yt-dlp` fallback (only if enabled and installed)
///
/// Every tier runs a 4 KB tail-range pre-flight check so 403-gated streams automatically fall through.
pub async fn resolve_audio_streams(
    http: &Client,
    rp: &RustyPipe,
    video_id: &str,
    quality_cfg: &QualityChangerConfig,
    is_logged_in: bool,
) -> Result<(ResolvedAudioStream, Vec<AudioStreamInfo>), String> {
    let visitor_data = get_or_fetch_visitor_data(http).await;

    // Tiers 1–4: Direct InnerTube clients with tail-range verification
    for client_kind in [
        InnertubePlayerClient::VisionOs,
        InnertubePlayerClient::VisionOsLegacy,
        InnertubePlayerClient::AndroidVr,
        InnertubePlayerClient::Ios,
    ] {
        if let Ok(tier_streams) =
            resolve_via_innertube_client(http, video_id, client_kind, visitor_data.as_deref()).await
        {
            if let Some(verified) = select_verified_stream(http, tier_streams, quality_cfg).await {
                return Ok(verified);
            }
        }
    }

    // Tier 5: RustyPipe unauthenticated first, then authenticated for private/age-gated tracks
    {
        let mut player_res = rp.query().player(video_id).await;
        if player_res.is_err() && is_logged_in {
            player_res = rp.query().authenticated().player(video_id).await;
        }

        if let Ok(player) = player_res {
            let mut rp_candidates = Vec::new();
            for s in player.audio_streams {
                if s.url.is_empty() {
                    continue;
                }
                let codec_str = match s.codec {
                    AudioCodec::Opus => "OPUS",
                    AudioCodec::Mp4a => "AAC",
                    _ => continue,
                };
                let bitrate_kbps = (s.average_bitrate.max(s.bitrate) / 1000).max(32);
                let sample_rate = if codec_str == "OPUS" { 48_000 } else { 44_100 };
                let quality_label = format!("{codec_str} • {bitrate_kbps} kbps");

                let rp_dur = s
                    .duration_ms
                    .map(|ms| ms as f64 / 1000.0)
                    .filter(|&d| d > 1.0)
                    .unwrap_or(player.details.duration as f64);

                rp_candidates.push(ResolvedAudioStream {
                    info: AudioStreamInfo {
                        itag: s.itag,
                        codec: codec_str.into(),
                        bitrate_kbps,
                        sample_rate,
                        quality_label,
                        source: "rustypipe".into(),
                    },
                    url: s.url,
                    content_length: s.size,
                    mime_type: s.mime,
                    user_agent: None,
                    duration_secs: rp_dur,
                });
            }
            if let Some(verified) = select_verified_stream(http, rp_candidates, quality_cfg).await {
                return Ok(verified);
            }
        }
    }

    // Tier 6: Optional yt-dlp fallback
    if quality_cfg.yt_dlp_fallback {
        if let Ok(mut fallback_streams) =
            resolve_via_yt_dlp(video_id, &quality_cfg.yt_dlp_path).await
        {
            fallback_streams.sort_by_key(|a| std::cmp::Reverse(a.info.bitrate_kbps));
            let available_infos: Vec<AudioStreamInfo> =
                fallback_streams.iter().map(|c| c.info.clone()).collect();
            if let Some(chosen) = pick_preferred_stream(&fallback_streams, quality_cfg) {
                return Ok((chosen, available_infos));
            }
        }
    }

    Err("Unable to resolve a playable audio stream from YouTube Music (all clients returned 403 or unavailable; enable yt-dlp fallback in Settings if needed)".into())
}

pub fn pick_preferred_stream(
    candidates: &[ResolvedAudioStream],
    cfg: &QualityChangerConfig,
) -> Option<ResolvedAudioStream> {
    if candidates.is_empty() {
        return None;
    }

    let codec_filtered: Vec<&ResolvedAudioStream> = match cfg.codec_preference {
        CodecPreference::Opus => candidates
            .iter()
            .filter(|c| c.info.codec.eq_ignore_ascii_case("OPUS"))
            .collect(),
        CodecPreference::Aac => candidates
            .iter()
            .filter(|c| c.info.codec.eq_ignore_ascii_case("AAC"))
            .collect(),
        CodecPreference::Auto => candidates.iter().collect(),
    };

    let pool: Vec<&ResolvedAudioStream> = if codec_filtered.is_empty() {
        candidates.iter().collect()
    } else {
        codec_filtered
    };

    let selected = match cfg.preference {
        QualityPreference::Auto | QualityPreference::Best => pool.first().copied(),
        QualityPreference::High => pool
            .iter()
            .find(|c| c.info.bitrate_kbps >= 120 && c.info.bitrate_kbps <= 200)
            .copied()
            .or_else(|| pool.first().copied()),
        QualityPreference::Medium => pool
            .iter()
            .min_by_key(|c| (c.info.bitrate_kbps as i32 - 128).abs())
            .copied(),
        QualityPreference::Low => pool.last().copied(),
    };

    selected.cloned().or_else(|| candidates.first().cloned())
}

async fn resolve_via_yt_dlp(
    video_id: &str,
    custom_path: &str,
) -> Result<Vec<ResolvedAudioStream>, String> {
    if !is_valid_youtube_id(video_id) {
        return Err("Invalid video ID".into());
    }
    let bin = validate_yt_dlp_path(custom_path)?;

    let url = format!("https://music.youtube.com/watch?v={video_id}");
    let mut cmd = tokio::process::Command::new(&bin);
    cmd.args([
        "--ignore-config",
        "--no-exec",
        "-J",
        "--no-playlist",
        "--no-warnings",
        "--",
        &url,
    ])
    .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);

    let output = tokio::time::timeout(std::time::Duration::from_secs(15), cmd.output())
        .await
        .map_err(|_| "yt-dlp timed out after 15s".to_string())?
        .map_err(|e| format!("yt-dlp not available: {e}"))?;

    if !output.status.success() {
        return Err("yt-dlp exited with error".into());
    }

    let json: Value =
        serde_json::from_slice(&output.stdout).map_err(|e| format!("yt-dlp json parse: {e}"))?;
    let formats = json
        .get("formats")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "no formats in yt-dlp output".to_string())?;

    let yt_dlp_dur = json.get("duration").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let mut out = Vec::new();
    for f in formats {
        let vcodec = f.get("vcodec").and_then(|v| v.as_str()).unwrap_or("none");
        let acodec = f.get("acodec").and_then(|v| v.as_str()).unwrap_or("none");
        if vcodec != "none" || acodec == "none" {
            continue;
        }
        let Some(stream_url) = f.get("url").and_then(|v| v.as_str()) else {
            continue;
        };
        let codec_label = if acodec.contains("opus") {
            "OPUS"
        } else if acodec.contains("mp4a") || acodec.contains("aac") {
            "AAC"
        } else {
            continue;
        };
        let abr = f.get("abr").and_then(|v| v.as_f64()).unwrap_or(128.0) as u32;
        let itag = f
            .get("format_id")
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(0);
        let filesize = f
            .get("filesize")
            .or_else(|| f.get("filesize_approx"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let mime = if codec_label == "OPUS" {
            "audio/webm"
        } else {
            "audio/mp4"
        };

        out.push(ResolvedAudioStream {
            info: AudioStreamInfo {
                itag,
                codec: codec_label.into(),
                bitrate_kbps: abr.max(32),
                sample_rate: if codec_label == "OPUS" {
                    48_000
                } else {
                    44_100
                },
                quality_label: format!("{codec_label} • {} kbps (yt-dlp)", abr.max(32)),
                source: "yt-dlp".into(),
            },
            url: stream_url.to_string(),
            content_length: filesize,
            mime_type: mime.into(),
            user_agent: None,
            duration_secs: yt_dlp_dur,
        });
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_tvhtml5_tracks_and_playlists() {
        let sample = json!({
            "contents": {
                "items": [
                    {
                        "tileRenderer": {
                            "onSelectCommand": { "watchEndpoint": { "videoId": "abc123xyz" } },
                            "metadata": {
                                "tileMetadataRenderer": {
                                    "title": { "simpleText": "Helvegen" },
                                    "lines": [{ "lineRenderer": { "items": [{ "lineItemRenderer": { "text": { "simpleText": "Wardruna" } } }] } }]
                                }
                            },
                            "header": {
                                "tileHeaderRenderer": {
                                    "thumbnail": { "thumbnails": [{ "url": "https://img/1.jpg" }] },
                                    "thumbnailOverlays": [{ "thumbnailOverlayTimeStatusRenderer": { "text": { "simpleText": "7:11" } } }]
                                }
                            }
                        }
                    },
                    {
                        "tileRenderer": {
                            "onSelectCommand": { "browseEndpoint": { "browseId": "VLPL12345" } },
                            "metadata": {
                                "tileMetadataRenderer": {
                                    "title": { "simpleText": "Late Night Mix" }
                                }
                            }
                        }
                    }
                ]
            }
        });

        let mut tracks = Vec::new();
        extract_tv_tracks(&sample, &mut tracks, 10);
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].video_id, "abc123xyz");
        assert_eq!(tracks[0].title, "Helvegen");
        assert_eq!(tracks[0].artist, "Wardruna");
        assert_eq!(tracks[0].duration_secs, 431);

        let mut playlists = Vec::new();
        extract_tv_playlists(&sample, &mut playlists, 10);
        assert_eq!(playlists.len(), 1);
        assert_eq!(playlists[0].id, "PL12345");
        assert_eq!(playlists[0].title, "Late Night Mix");
    }

    #[test]
    fn parses_data_api_playlist_items_and_iso_durations() {
        assert_eq!(parse_iso8601_duration("PT3M42S"), 222);
        assert_eq!(parse_iso8601_duration("PT1H2M5S"), 3725);

        let sample = json!({
            "items": [{
                "contentDetails": { "videoId": "vid999" },
                "snippet": {
                    "title": "Fehu",
                    "videoOwnerChannelTitle": "Wardruna - Topic",
                    "thumbnails": { "high": { "url": "https://img/fehu.jpg" } }
                }
            }]
        });
        let tracks = parse_data_api_playlist_items(&sample);
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].artist, "Wardruna");
        assert_eq!(tracks[0].video_id, "vid999");
    }

    #[test]
    fn validate_yt_dlp_path_allows_default_and_named_binary_only() {
        assert_eq!(validate_yt_dlp_path("").unwrap(), "yt-dlp");
        assert_eq!(validate_yt_dlp_path("yt-dlp").unwrap(), "yt-dlp");
        assert_eq!(
            validate_yt_dlp_path(r"C:\tools\yt-dlp.exe").unwrap(),
            r"C:\tools\yt-dlp.exe"
        );
        assert_eq!(
            validate_yt_dlp_path(r"C:\tools\yt-dlp_x86.exe").unwrap(),
            r"C:\tools\yt-dlp_x86.exe"
        );

        assert!(validate_yt_dlp_path("cmd.exe").is_err());
        assert!(validate_yt_dlp_path(r"C:\Windows\System32\powershell.exe").is_err());
        assert!(validate_yt_dlp_path("yt-dlp\n--exec").is_err());
    }

    #[test]
    fn rejects_script_extensions_in_yt_dlp_path() {
        assert_eq!(validate_yt_dlp_path("").unwrap(), "yt-dlp");
        assert_eq!(validate_yt_dlp_path("yt-dlp").unwrap(), "yt-dlp");
        assert_eq!(validate_yt_dlp_path("yt-dlp.exe").unwrap(), "yt-dlp.exe");
        assert_eq!(
            validate_yt_dlp_path(r"C:\Tools\yt-dlp_x86.exe").unwrap(),
            r"C:\Tools\yt-dlp_x86.exe"
        );

        assert!(validate_yt_dlp_path(r"C:\tools\yt-dlp.bat").is_err());
        assert!(validate_yt_dlp_path("yt-dlp.cmd").is_err());
        assert!(validate_yt_dlp_path("yt-dlp.ps1").is_err());
        assert!(validate_yt_dlp_path("yt-dlp.vbs").is_err());
        assert!(validate_yt_dlp_path("yt-dlp.js").is_err());
        assert!(validate_yt_dlp_path("yt-dlp.com").is_err());
    }

    #[test]
    fn is_valid_youtube_id_rejects_query_injection() {
        assert!(is_valid_youtube_id("PL12345_abc-XYZ"));
        assert!(is_valid_youtube_id("LM"));
        assert!(is_valid_youtube_id("dQw4w9WgXcQ"));

        assert!(!is_valid_youtube_id(""));
        assert!(!is_valid_youtube_id("LM&mine=true"));
        assert!(!is_valid_youtube_id("../etc"));
        assert!(!is_valid_youtube_id("id with spaces"));
        assert!(!is_valid_youtube_id(&"a".repeat(65)));
    }

    fn make_stream(itag: u32, codec: &str, bitrate_kbps: u32) -> ResolvedAudioStream {
        ResolvedAudioStream {
            info: AudioStreamInfo {
                itag,
                codec: codec.into(),
                bitrate_kbps,
                sample_rate: if codec == "OPUS" { 48_000 } else { 44_100 },
                quality_label: format!("{codec} • {bitrate_kbps} kbps"),
                source: "rustypipe".into(),
            },
            url: format!("https://example.invalid/{itag}"),
            content_length: 1_000_000,
            mime_type: if codec == "OPUS" {
                "audio/webm".into()
            } else {
                "audio/mp4".into()
            },
            user_agent: None,
            duration_secs: 180.0,
        }
    }

    #[test]
    fn pick_preferred_stream_respects_codec_and_quality_tiers() {
        // Sorted descending by bitrate_kbps, matching resolve_audio_stream's invariant.
        let candidates = vec![
            make_stream(251, "OPUS", 256),
            make_stream(141, "AAC", 256),
            make_stream(250, "OPUS", 160),
            make_stream(140, "AAC", 128),
            make_stream(249, "OPUS", 64),
        ];

        let cfg = |preference, codec_preference| QualityChangerConfig {
            preference,
            codec_preference,
            ..QualityChangerConfig::default()
        };

        assert_eq!(
            pick_preferred_stream(
                &candidates,
                &cfg(QualityPreference::Best, CodecPreference::Auto)
            )
            .unwrap()
            .info
            .itag,
            251
        );
        assert_eq!(
            pick_preferred_stream(
                &candidates,
                &cfg(QualityPreference::High, CodecPreference::Auto)
            )
            .unwrap()
            .info
            .itag,
            250
        );
        assert_eq!(
            pick_preferred_stream(
                &candidates,
                &cfg(QualityPreference::Medium, CodecPreference::Auto)
            )
            .unwrap()
            .info
            .itag,
            140
        );
        assert_eq!(
            pick_preferred_stream(
                &candidates,
                &cfg(QualityPreference::Low, CodecPreference::Auto)
            )
            .unwrap()
            .info
            .itag,
            249
        );

        assert_eq!(
            pick_preferred_stream(
                &candidates,
                &cfg(QualityPreference::Best, CodecPreference::Opus)
            )
            .unwrap()
            .info
            .itag,
            251
        );
        assert_eq!(
            pick_preferred_stream(
                &candidates,
                &cfg(QualityPreference::Best, CodecPreference::Aac)
            )
            .unwrap()
            .info
            .itag,
            141
        );
        assert_eq!(
            pick_preferred_stream(
                &candidates,
                &cfg(QualityPreference::Low, CodecPreference::Aac)
            )
            .unwrap()
            .info
            .itag,
            140
        );

        // Falls back to remaining candidates when preferred codec is absent.
        let opus_only = vec![make_stream(251, "OPUS", 256), make_stream(249, "OPUS", 64)];
        assert_eq!(
            pick_preferred_stream(
                &opus_only,
                &cfg(QualityPreference::Best, CodecPreference::Aac)
            )
            .unwrap()
            .info
            .itag,
            251
        );

        // Empty slice returns None rather than panicking.
        assert!(
            pick_preferred_stream(&[], &cfg(QualityPreference::Best, CodecPreference::Auto))
                .is_none()
        );
    }

    #[test]
    fn parses_innertube_player_audio_streams_and_deprioritizes_he_aac() {
        let sample = json!({
            "playabilityStatus": { "status": "OK" },
            "videoDetails": { "lengthSeconds": "176" },
            "streamingData": {
                "adaptiveFormats": [
                    {
                        "itag": 139,
                        "url": "https://cdn.example/139",
                        "mimeType": "audio/mp4; codecs=\"mp4a.40.5\"",
                        "averageBitrate": 48800,
                        "bitrate": 50152,
                        "audioSampleRate": "22050",
                        "contentLength": "1300631",
                        "approxDurationMs": "176420"
                    },
                    {
                        "itag": 140,
                        "url": "https://cdn.example/140",
                        "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"",
                        "averageBitrate": 129502,
                        "bitrate": 130677,
                        "audioSampleRate": "44100",
                        "contentLength": "3449447"
                    },
                    {
                        "itag": 251,
                        "url": "https://cdn.example/251",
                        "mimeType": "audio/webm; codecs=\"opus\"",
                        "averageBitrate": 128930,
                        "bitrate": 136544,
                        "audioSampleRate": "48000",
                        "contentLength": "3433755",
                        "approxDurationMs": "176420"
                    },
                    {
                        "itag": 137,
                        "url": "https://cdn.example/video",
                        "mimeType": "video/mp4; codecs=\"avc1.640028\""
                    }
                ]
            }
        });

        let streams =
            parse_innertube_player_audio_streams(&sample, "innertube-visionos", Some(VISIONOS_UA));
        assert_eq!(streams.len(), 2);
        assert!(streams.iter().all(|s| s.info.itag != 139));
        let opus = streams.iter().find(|s| s.info.itag == 251).expect("opus");
        assert_eq!(opus.info.codec, "OPUS");
        assert_eq!(opus.info.sample_rate, 48_000);
        assert_eq!(opus.content_length, 3_433_755);
        assert_eq!(opus.user_agent.as_deref(), Some(VISIONOS_UA));
        assert!((opus.duration_secs - 176.42).abs() < 0.01);
        let aac = streams.iter().find(|s| s.info.itag == 140).expect("aac");
        assert_eq!(aac.info.codec, "AAC");
        assert_eq!(aac.info.sample_rate, 44_100);
        assert!((aac.duration_secs - 176.0).abs() < 0.01);
    }

    #[test]
    fn cleans_ytm_subtitles_and_extracts_next_radio_tracks() {
        assert_eq!(clean_ytm_track_subtitle("Song • Joji"), "Joji");
        assert_eq!(clean_ytm_track_subtitle("moshc0re • 58K plays"), "moshc0re");
        assert_eq!(
            clean_ytm_track_subtitle("Song • Don Toliver, CHASE B & SoFaygo • 14M plays"),
            "Don Toliver, CHASE B & SoFaygo"
        );

        let radio_sample = json!({
            "contents": {
                "playlistPanelRenderer": {
                    "contents": [{
                        "playlistPanelVideoRenderer": {
                            "videoId": "rad12345678",
                            "title": { "runs": [{ "text": "Satellite" }] },
                            "shortBylineText": {
                                "runs": [{
                                    "text": "Don Toliver",
                                    "navigationEndpoint": {
                                        "browseEndpoint": { "browseId": "UC_don_toliver_123" }
                                    }
                                }]
                            },
                            "lengthText": { "runs": [{ "text": "3:18" }] },
                            "thumbnail": { "thumbnails": [{ "url": "https://img/sat.jpg" }] }
                        }
                    }]
                }
            }
        });
        let mut tracks = Vec::new();
        extract_next_radio_tracks(&radio_sample, &mut tracks, 20);
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].video_id, "rad12345678");
        assert_eq!(tracks[0].title, "Satellite");
        assert_eq!(tracks[0].artist, "Don Toliver");
        assert_eq!(tracks[0].artist_id.as_deref(), Some("UC_don_toliver_123"));
        assert_eq!(tracks[0].duration_secs, 198);
    }

    #[test]
    fn parses_web_remix_liked_tracks_continuation_and_playlists() {
        let liked_sample = json!({
            "contents": {
                "musicPlaylistShelfRenderer": {
                    "contents": [{
                        "musicResponsiveListItemRenderer": {
                            "playlistItemData": { "videoId": "dHq_AS62ioY" },
                            "thumbnail": {
                                "musicThumbnailRenderer": {
                                    "thumbnail": { "thumbnails": [{ "url": "https://lh3.googleusercontent.com/art.jpg" }] }
                                }
                            },
                            "flexColumns": [
                                { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "NITROUS" }] } } },
                                {
                                    "musicResponsiveListItemFlexColumnRenderer": {
                                        "text": {
                                            "runs": [
                                                {
                                                    "text": "Joji",
                                                    "navigationEndpoint": { "browseEndpoint": { "browseId": "UCFl7yKfcRcBxZN0sr98s0Xw" } }
                                                },
                                                { "text": " • " },
                                                {
                                                    "text": "Nectar",
                                                    "navigationEndpoint": { "browseEndpoint": { "browseId": "MPREb_123" } }
                                                }
                                            ]
                                        }
                                    }
                                }
                            ],
                            "fixedColumns": [
                                { "musicResponsiveListItemFixedColumnRenderer": { "text": { "runs": [{ "text": "2:12" }] } } }
                            ]
                        }
                    }],
                    "continuations": [{
                        "nextContinuationData": { "continuation": "4qmFsgNextPageToken" }
                    }]
                }
            }
        });

        let mut tracks = Vec::new();
        extract_web_remix_tracks(&liked_sample, &mut tracks, 50);
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].video_id, "dHq_AS62ioY");
        assert_eq!(tracks[0].title, "NITROUS");
        assert_eq!(tracks[0].artist, "Joji");
        assert_eq!(
            tracks[0].artist_id.as_deref(),
            Some("UCFl7yKfcRcBxZN0sr98s0Xw")
        );
        assert_eq!(tracks[0].album.as_deref(), Some("Nectar"));
        assert_eq!(tracks[0].album_id.as_deref(), Some("MPREb_123"));
        assert_eq!(tracks[0].duration_secs, 132);
        assert_eq!(
            extract_web_remix_continuation(&liked_sample).as_deref(),
            Some("4qmFsgNextPageToken")
        );

        let playlists_sample = json!({
            "items": [
                {
                    "musicTwoRowItemRenderer": {
                        "title": { "runs": [{ "text": "Liked Music" }] },
                        "navigationEndpoint": { "browseEndpoint": { "browseId": "VLLM" } }
                    }
                },
                {
                    "musicTwoRowItemRenderer": {
                        "title": { "runs": [{ "text": "Late Night Drive" }] },
                        "subtitle": { "runs": [{ "text": "Playlist • 42 songs" }] },
                        "navigationEndpoint": { "browseEndpoint": { "browseId": "VLPLxyz987" } },
                        "thumbnailRenderer": {
                            "musicThumbnailRenderer": {
                                "thumbnail": { "thumbnails": [{ "url": "https://img/pl.jpg" }] }
                            }
                        }
                    }
                }
            ]
        });

        let mut playlists = Vec::new();
        extract_web_remix_playlists(&playlists_sample, &mut playlists, 50);
        assert_eq!(playlists.len(), 1);
        assert_eq!(playlists[0].id, "PLxyz987");
        assert_eq!(playlists[0].title, "Late Night Drive");
        assert_eq!(playlists[0].subtitle, "Playlist • 42 songs");
    }

    #[test]
    fn normalizes_protocol_relative_thumbnail_urls() {
        assert_eq!(
            normalize_thumbnail_url("//lh3.googleusercontent.com/cover.jpg"),
            "https://lh3.googleusercontent.com/cover.jpg"
        );
        assert_eq!(
            normalize_thumbnail_url("https://i.ytimg.com/vi/abc/hqdefault.jpg"),
            "https://i.ytimg.com/vi/abc/hqdefault.jpg"
        );
        assert_eq!(normalize_thumbnail_url("   "), "");
    }

    #[test]
    fn builds_like_request_body_and_rejects_invalid_video_id() {
        let body = build_like_request_body("dQw4w9WgXcQ").expect("valid ID should succeed");
        assert_eq!(
            body.pointer("/target/videoId").and_then(|v| v.as_str()),
            Some("dQw4w9WgXcQ")
        );
        assert_eq!(
            body.pointer("/context/client/clientName")
                .and_then(|v| v.as_str()),
            Some("WEB_REMIX")
        );
        assert!(build_like_request_body("bad/id?x=1").is_err());
    }

    #[test]
    fn deduplicates_tracks_by_video_id_and_normalized_title_artist() {
        let existing = vec![TrackItem {
            video_id: "vid_atv".into(),
            title: "SLOW DANCING IN THE DARK".into(),
            artist: "Joji".into(),
            artist_id: None,
            album: None,
            album_id: None,
            duration_secs: 210,
            thumbnail_url: String::new(),
        }];
        let omv_dup = TrackItem {
            video_id: "vid_omv".into(),
            title: "slow dancing in the dark ".into(),
            artist: "  joji".into(),
            artist_id: None,
            album: None,
            album_id: None,
            duration_secs: 218,
            thumbnail_url: String::new(),
        };
        let distinct = TrackItem {
            video_id: "vid_other".into(),
            title: "Glimpse of Us".into(),
            artist: "Joji".into(),
            artist_id: None,
            album: None,
            album_id: None,
            duration_secs: 234,
            thumbnail_url: String::new(),
        };
        assert!(is_duplicate_track(&existing, &omv_dup));
        assert!(!is_duplicate_track(&existing, &distinct));
    }

    #[test]
    fn dedupe_artist_tracks_prefers_album_and_duration_over_video_duplicates() {
        let video_first = TrackItem {
            video_id: "mv_1".into(),
            title: "COMË N GO".into(),
            artist: "Yeat".into(),
            artist_id: None,
            album: None,
            album_id: None,
            duration_secs: 0,
            thumbnail_url: String::new(),
        };
        let audio_album = TrackItem {
            video_id: "atv_1".into(),
            title: "COMË N GO".into(),
            artist: "Yeat".into(),
            artist_id: Some("UCyeat".into()),
            album: Some("DANGEROUS SUMMER".into()),
            album_id: Some("MPREb_1".into()),
            duration_secs: 162,
            thumbnail_url: String::new(),
        };
        let other = TrackItem {
            video_id: "atv_2".into(),
            title: "Out thë way".into(),
            artist: "Yeat".into(),
            artist_id: Some("UCyeat".into()),
            album: Some("Lyfë".into()),
            album_id: None,
            duration_secs: 150,
            thumbnail_url: String::new(),
        };

        let deduped = dedupe_artist_tracks(vec![video_first, audio_album.clone(), other]);
        assert_eq!(deduped.len(), 2);
        assert_eq!(deduped[0].video_id, "atv_1");
        assert_eq!(deduped[0].album.as_deref(), Some("DANGEROUS SUMMER"));
        assert_eq!(deduped[0].duration_secs, 162);
    }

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
                    }
                ]
            }
        });
        let streams = parse_innertube_player_video_streams(&sample, Some(VISIONOS_UA), true);
        assert_eq!(streams.len(), 4);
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
