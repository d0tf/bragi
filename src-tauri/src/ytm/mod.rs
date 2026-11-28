use crate::config::{CodecPreference, DoNotTrackConfig, QualityChangerConfig, QualityPreference};
use crate::models::{
    AudioStreamInfo, CollectionDetail, HomeShelf, LibraryData, ResolvedAudioStream, ShelfItem,
    TrackItem,
};
use crate::plugins::do_not_track::DoNotTrackGuard;
use reqwest::Client;
use rustypipe::client::RustyPipe;
use rustypipe::model::{AudioCodec, Thumbnail};
use serde_json::{json, Value};

const YTM_BROWSE_URL: &str = "https://music.youtube.com/youtubei/v1/browse?prettyPrint=false";
const TV_BROWSE_URL: &str = "https://www.youtube.com/youtubei/v1/browse?prettyPrint=false";
const YT_PLAYER_URL: &str = "https://www.youtube.com/youtubei/v1/player?prettyPrint=false";
const YT_DATA_API_BASE: &str = "https://www.googleapis.com/youtube/v3";

const ANDROID_VR_UA: &str = "com.google.android.apps.youtube.vr.oculus/1.60.19 (Linux; U; Android 12L; eureka-user Build/SQ3A.220605.009.A1) gzip";
const IOS_UA: &str = "com.google.ios.youtube/20.10.4 (iPhone16,2; U; CPU iOS 18_3_2 like Mac OS X;)";

pub fn validate_yt_dlp_path(custom_path: &str) -> Result<String, String> {
    if custom_path.chars().any(|c| c.is_control()) {
        return Err("yt-dlp path must not contain control characters".into());
    }
    let trimmed = custom_path.trim();
    if trimmed.is_empty() {
        return Ok("yt-dlp".to_string());
    }
    let stem = std::path::Path::new(trimmed)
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
        subtitle: t.artist.clone(),
        thumbnail_url: t.thumbnail_url.clone(),
        kind: "track".into(),
        video_id: Some(t.video_id.clone()),
        duration_secs: Some(t.duration_secs),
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

            for key in ["playlistVideoRenderer", "gridVideoRenderer", "videoRenderer"] {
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
                            });
                            return;
                        }
                    }
                }
            }
            if let Some(pl) = map.get("gridPlaylistRenderer").or_else(|| map.get("playlistRenderer")) {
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
                            subtitle: if count.is_empty() { "Playlist".into() } else { count },
                            thumbnail_url: thumb,
                            kind: "playlist".into(),
                            video_id: None,
                            duration_secs: None,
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
async fn fetch_data_api_playlists(http: &Client, access_token: &str) -> Result<Vec<ShelfItem>, String> {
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
async fn fetch_data_api_liked_videos(http: &Client, access_token: &str) -> Result<Vec<TrackItem>, String> {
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
            if title.is_empty()
                || title == "Deleted video"
                || title == "Private video"
            {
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

/// Fetch YouTube Music Home feed:
/// - When signed in via OAuth: prepends personalized shelves (**Listen Again**, **Your Playlists**,
///   **Mixed For You** seeded from your liked/history tracks) via `TVHTML5` + Data API v3.
/// - Always fetches live `FEmusic_home` (**Quick Picks**, **Today's Hits**) with proper `WEB_REMIX` headers,
///   plus Charts & New Releases from `rustypipe`.
pub async fn fetch_home_shelves(
    http: &Client,
    rp: &RustyPipe,
    is_logged_in: bool,
    local_recent: &[TrackItem],
    dnt_cfg: &DoNotTrackConfig,
    dnt_guard: &DoNotTrackGuard,
) -> Vec<HomeShelf> {
    let mut shelves: Vec<HomeShelf> = Vec::new();

    // 1. Personalized OAuth shelves when signed in (strictly music-focused on Home;
    // full YouTube watch history remains accessible in Library -> History)
    if is_logged_in {
        if let Ok(token) = rp.user_auth_access_token().await {
            let (lib, tv_music) = tokio::join!(
                fetch_oauth_library_parts(http, &token),
                tv_browse(http, &token, "FEmusic")
            );

            // Seeded "Quick Picks For You" from latest liked song or Bragi recent track
            let seed_track = lib
                .liked_tracks
                .first()
                .or_else(|| local_recent.first())
                .cloned();
            if let Some(seed) = seed_track {
                let radio = fetch_radio_up_next(rp, &seed.video_id).await;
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
                    items: local_recent.iter().take(12).map(track_to_shelf_item).collect(),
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
            items: local_recent.iter().take(12).map(track_to_shelf_item).collect(),
        });
    }

    // 2. Live WEB_REMIX FEmusic_home shelves (Quick Picks, Today's Hits) with proper headers
    if let Ok(mut ytm_shelves) = fetch_web_remix_home(http, dnt_cfg, dnt_guard).await {
        for s in ytm_shelves.drain(..) {
            if !shelves
                .iter()
                .any(|existing| existing.title.eq_ignore_ascii_case(&s.title))
            {
                shelves.push(s);
            }
        }
    }

    // 3. Charts & New Releases from RustyPipe
    if let Ok(charts) = rp.query().music_charts(None).await {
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

    if let Ok(albums) = rp.query().music_new_albums().await {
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
                    })
                    .collect(),
            });
        }
    }

    shelves
}

async fn fetch_web_remix_home(
    http: &Client,
    dnt_cfg: &DoNotTrackConfig,
    dnt_guard: &DoNotTrackGuard,
) -> Result<Vec<HomeShelf>, String> {
    let headers = dnt_guard.privacy_headers(dnt_cfg);

    let body = json!({
        "browseId": "FEmusic_home",
        "context": {
            "client": {
                "clientName": "WEB_REMIX",
                "clientVersion": "1.20250401.01.00",
                "hl": "en",
                "gl": "US"
            }
        }
    });

    let mut json: Value = http
        .post(YTM_BROWSE_URL)
        .headers(headers)
        .header("Origin", "https://music.youtube.com")
        .header("Referer", "https://music.youtube.com/")
        .header("X-YouTube-Client-Name", "67")
        .header("X-YouTube-Client-Version", "1.20250401.01.00")
        .header("Cookie", "SOCS=CAI")
        .json(&body)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;

    dnt_guard.prune_ad_fields(&mut json, dnt_cfg);

    let sections = json
        .pointer("/contents/singleColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "missing home sections".to_string())?;

    let mut shelves = Vec::new();
    for section in sections {
        let Some(carousel) = section.get("musicCarouselShelfRenderer") else {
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
                let item_sub = card
                    .pointer("/subtitle/runs")
                    .and_then(|v| v.as_array())
                    .map(|runs| {
                        runs.iter()
                            .filter_map(|r| r.get("text").and_then(|t| t.as_str()))
                            .collect::<String>()
                    })
                    .unwrap_or_default();
                let thumb = best_json_thumbnail(
                    card.pointer("/thumbnailRenderer/musicThumbnailRenderer/thumbnail/thumbnails")
                        .unwrap_or(&Value::Null),
                );

                if let Some(vid) = card
                    .pointer("/navigationEndpoint/watchEndpoint/videoId")
                    .and_then(|v| v.as_str())
                {
                    items.push(ShelfItem {
                        id: vid.to_string(),
                        title: item_title,
                        subtitle: item_sub,
                        thumbnail_url: thumb,
                        kind: "track".into(),
                        video_id: Some(vid.to_string()),
                        duration_secs: None,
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
                    items.push(ShelfItem {
                        id: browse_id.to_string(),
                        title: item_title,
                        subtitle: item_sub,
                        thumbnail_url: thumb,
                        kind: kind.into(),
                        video_id: None,
                        duration_secs: None,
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
                    .pointer("/flexColumns/0/musicResponsiveListItemFlexColumnRenderer/text/runs/0/text")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let item_sub = row
                    .pointer("/flexColumns/1/musicResponsiveListItemFlexColumnRenderer/text/runs")
                    .and_then(|v| v.as_array())
                    .map(|runs| {
                        runs.iter()
                            .filter_map(|r| r.get("text").and_then(|t| t.as_str()))
                            .take(3)
                            .collect::<String>()
                    })
                    .unwrap_or_default();
                let thumb = best_json_thumbnail(
                    row.pointer("/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails")
                        .unwrap_or(&Value::Null),
                );

                if !item_title.is_empty() {
                    items.push(ShelfItem {
                        id: video_id.to_string(),
                        title: item_title,
                        subtitle: item_sub,
                        thumbnail_url: thumb,
                        kind: "track".into(),
                        video_id: Some(video_id.to_string()),
                        duration_secs: None,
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
    let res = rp
        .query()
        .music_search_tracks(query)
        .await
        .map_err(|e| format!("Search failed: {e}"))?;
    Ok(res.items.items.iter().map(map_rp_track).collect())
}

pub async fn search_collections(rp: &RustyPipe, query: &str) -> Result<Vec<ShelfItem>, String> {
    let mut items = Vec::new();
    if let Ok(albums) = rp.query().music_search_albums(query).await {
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
            });
        }
    }
    if let Ok(playlists) = rp.query().music_search_playlists(query, true).await {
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
            });
        }
    }
    Ok(items)
}

pub async fn get_collection(
    http: &Client,
    rp: &RustyPipe,
    is_logged_in: bool,
    id: &str,
    kind: &str,
) -> Result<CollectionDetail, String> {
    match kind {
        "album" => {
            let album = rp
                .query()
                .music_album(id)
                .await
                .map_err(|e| format!("Failed to load album: {e}"))?;
            let subtitle = album
                .artists
                .iter()
                .map(|a| a.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            Ok(CollectionDetail {
                id: album.id,
                title: album.name,
                subtitle,
                thumbnail_url: best_thumbnail(&album.cover),
                kind: "album".into(),
                tracks: album.tracks.iter().map(map_rp_track).collect(),
            })
        }
        "artist" => {
            let artist = rp
                .query()
                .music_artist(id, false)
                .await
                .map_err(|e| format!("Failed to load artist: {e}"))?;
            Ok(CollectionDetail {
                id: artist.id,
                title: artist.name,
                subtitle: "Artist • Top Songs".into(),
                thumbnail_url: best_thumbnail(&artist.header_image),
                kind: "artist".into(),
                tracks: artist.tracks.iter().map(map_rp_track).collect(),
            })
        }
        _ => {
            let clean_id = id.strip_prefix("VL").unwrap_or(id);

            // 1. Public playlist via RustyPipe
            if let Ok(pl) = rp.query().music_playlist(clean_id).await {
                if !pl.tracks.items.is_empty() {
                    let subtitle = pl
                        .channel
                        .as_ref()
                        .map(|c| c.name.clone())
                        .unwrap_or_else(|| "Playlist".into());
                    return Ok(CollectionDetail {
                        id: pl.id,
                        title: pl.name,
                        subtitle,
                        thumbnail_url: best_thumbnail(&pl.thumbnail),
                        kind: "playlist".into(),
                        tracks: pl.tracks.items.iter().map(map_rp_track).collect(),
                    });
                }
            }

            // 2. Private / Authenticated user playlist via OAuth (Data API v3 + TVHTML5 fallback)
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
                        return Ok(CollectionDetail {
                            id: clean_id.to_string(),
                            title: if clean_id == "LM" {
                                "Liked Music".into()
                            } else {
                                "Playlist".into()
                            },
                            subtitle: format!("{} tracks • Synced via Google OAuth", tracks.len()),
                            thumbnail_url: thumb,
                            kind: "playlist".into(),
                            tracks,
                        });
                    }
                }
            }

            Err("Failed to load playlist. Make sure you are signed in if this is a private playlist.".into())
        }
    }
}

pub async fn fetch_radio_up_next(rp: &RustyPipe, video_id: &str) -> Vec<TrackItem> {
    match rp.query().music_radio_track(video_id).await {
        Ok(pl) => pl
            .items
            .iter()
            .filter(|t| t.id != video_id)
            .take(15)
            .map(map_rp_track)
            .collect(),
        Err(_) => Vec::new(),
    }
}

pub async fn fetch_library(
    http: &Client,
    rp: &RustyPipe,
    is_logged_in: bool,
    local_recent: Vec<TrackItem>,
) -> LibraryData {
    if !is_logged_in {
        return LibraryData {
            liked_tracks: Vec::new(),
            playlists: Vec::new(),
            history: Vec::new(),
            local_recent,
            sync_notice: None,
        };
    }

    let token = match rp.user_auth_access_token().await {
        Ok(t) => t,
        Err(e) => {
            return LibraryData {
                liked_tracks: Vec::new(),
                playlists: Vec::new(),
                history: Vec::new(),
                local_recent,
                sync_notice: Some(format!(
                    "OAuth session could not be refreshed ({e}). Try signing out and signing in again via your browser."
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
            "No playlists, liked songs, or history items were returned for this Google account.".into()
        } else {
            format!(
                "Google restricted OAuth library sync for this account ({}).",
                parts.diagnostics.join(" · ")
            )
        };
        Some(detail)
    } else {
        None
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
    AndroidVr,
    Ios,
}

async fn resolve_via_innertube_client(
    http: &Client,
    video_id: &str,
    client_kind: InnertubePlayerClient,
) -> Result<Vec<ResolvedAudioStream>, String> {
    let (body, ua, source_label) = match client_kind {
        InnertubePlayerClient::AndroidVr => (
            json!({
                "videoId": video_id,
                "context": {
                    "client": {
                        "clientName": "ANDROID_VR",
                        "clientVersion": "1.60.19",
                        "deviceMake": "Oculus",
                        "deviceModel": "Quest 3",
                        "androidSdkVersion": 32,
                        "osName": "Android",
                        "osVersion": "12L",
                        "hl": "en",
                        "gl": "US"
                    }
                },
                "contentCheckOk": true,
                "racyCheckOk": true
            }),
            ANDROID_VR_UA,
            "innertube-vr",
        ),
        InnertubePlayerClient::Ios => (
            json!({
                "videoId": video_id,
                "context": {
                    "client": {
                        "clientName": "IOS",
                        "clientVersion": "20.10.4",
                        "deviceMake": "Apple",
                        "deviceModel": "iPhone16,2",
                        "osName": "iPhone",
                        "osVersion": "18.3.2.22D82",
                        "hl": "en",
                        "gl": "US"
                    }
                },
                "contentCheckOk": true,
                "racyCheckOk": true
            }),
            IOS_UA,
            "innertube-ios",
        ),
    };

    let resp = http
        .post(YT_PLAYER_URL)
        .header("User-Agent", ua)
        .json(&body)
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

    let streams = parse_innertube_player_audio_streams(&val, source_label);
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
) -> Vec<ResolvedAudioStream> {
    let Some(formats) = val
        .pointer("/streamingData/adaptiveFormats")
        .and_then(|v| v.as_array())
    else {
        return Vec::new();
    };

    let mut primary = Vec::new();
    let mut he_aac_fallback = Vec::new();

    for f in formats {
        let Some(url) = f.get("url").and_then(|v| v.as_str()).filter(|u| !u.is_empty()) else {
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
        let avg_br = f.get("averageBitrate").and_then(|v| v.as_u64()).unwrap_or(0);
        let max_br = f.get("bitrate").and_then(|v| v.as_u64()).unwrap_or(0);
        let bitrate_kbps = ((avg_br.max(max_br) / 1000) as u32).max(32);
        let sample_rate = f
            .get("audioSampleRate")
            .and_then(|v| v.as_str().and_then(|s| s.parse::<u32>().ok()).or_else(|| v.as_u64().map(|n| n as u32)))
            .unwrap_or(if is_opus { 48_000 } else { 44_100 });
        let itag = f.get("itag").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        let content_length = f
            .get("contentLength")
            .and_then(|v| v.as_str().and_then(|s| s.parse::<u64>().ok()).or_else(|| v.as_u64()))
            .unwrap_or(0);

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

/// Resolve all adaptive audio streams for `video_id` using a 4-tier pure-Rust cascade:
/// 1. Direct InnerTube `ANDROID_VR` (direct unencrypted Opus + AAC-LC streams)
/// 2. Direct InnerTube `IOS` (direct unencrypted audio streams)
/// 3. `rustypipe` unauthenticated → authenticated fallback
/// 4. Optional `yt-dlp` fallback (only if enabled and installed)
pub async fn resolve_audio_streams(
    http: &Client,
    rp: &RustyPipe,
    video_id: &str,
    quality_cfg: &QualityChangerConfig,
    is_logged_in: bool,
) -> Result<(ResolvedAudioStream, Vec<AudioStreamInfo>), String> {
    let mut candidates: Vec<ResolvedAudioStream> = Vec::new();

    // Tier 1: Direct InnerTube ANDROID_VR
    if let Ok(mut vr_streams) =
        resolve_via_innertube_client(http, video_id, InnertubePlayerClient::AndroidVr).await
    {
        candidates.append(&mut vr_streams);
    }

    // Tier 2: Direct InnerTube IOS
    if candidates.is_empty() {
        if let Ok(mut ios_streams) =
            resolve_via_innertube_client(http, video_id, InnertubePlayerClient::Ios).await
        {
            candidates.append(&mut ios_streams);
        }
    }

    // Tier 3: RustyPipe unauthenticated first (unlocks Desktop/Ios even when signed in),
    // then authenticated only if still empty (for private/age-gated tracks)
    if candidates.is_empty() {
        let mut player_res = rp.query().player(video_id).await;
        if player_res.is_err() && is_logged_in {
            player_res = rp.query().authenticated().player(video_id).await;
        }

        if let Ok(player) = player_res {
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

                candidates.push(ResolvedAudioStream {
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
                });
            }
        }
    }

    // Tier 4: Optional yt-dlp fallback
    if candidates.is_empty() && quality_cfg.yt_dlp_fallback {
        if let Ok(mut fallback_streams) =
            resolve_via_yt_dlp(video_id, &quality_cfg.yt_dlp_path).await
        {
            candidates.append(&mut fallback_streams);
        }
    }

    if candidates.is_empty() {
        return Err("Unable to resolve audio stream from YouTube Music (enable yt-dlp fallback in Settings if YouTube changed stream protection)".into());
    }

    candidates.sort_by(|a, b| b.info.bitrate_kbps.cmp(&a.info.bitrate_kbps));

    let available_infos: Vec<AudioStreamInfo> =
        candidates.iter().map(|c| c.info.clone()).collect();
    let chosen = pick_preferred_stream(&candidates, quality_cfg)
        .ok_or_else(|| "Unable to select audio stream from available candidates".to_string())?;

    Ok((chosen, available_infos))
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
    let output = tokio::process::Command::new(&bin)
        .args(["-J", "--no-playlist", "--no-warnings", "--", &url])
        .output()
        .await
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
                sample_rate: if codec_label == "OPUS" { 48_000 } else { 44_100 },
                quality_label: format!("{codec_label} • {} kbps (yt-dlp)", abr.max(32)),
                source: "yt-dlp".into(),
            },
            url: stream_url.to_string(),
            content_length: filesize,
            mime_type: mime.into(),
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
            pick_preferred_stream(&candidates, &cfg(QualityPreference::Best, CodecPreference::Auto))
                .unwrap()
                .info
                .itag,
            251
        );
        assert_eq!(
            pick_preferred_stream(&candidates, &cfg(QualityPreference::High, CodecPreference::Auto))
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
            pick_preferred_stream(&candidates, &cfg(QualityPreference::Low, CodecPreference::Auto))
                .unwrap()
                .info
                .itag,
            249
        );

        assert_eq!(
            pick_preferred_stream(&candidates, &cfg(QualityPreference::Best, CodecPreference::Opus))
                .unwrap()
                .info
                .itag,
            251
        );
        assert_eq!(
            pick_preferred_stream(&candidates, &cfg(QualityPreference::Best, CodecPreference::Aac))
                .unwrap()
                .info
                .itag,
            141
        );
        assert_eq!(
            pick_preferred_stream(&candidates, &cfg(QualityPreference::Low, CodecPreference::Aac))
                .unwrap()
                .info
                .itag,
            140
        );

        // Falls back to remaining candidates when preferred codec is absent.
        let opus_only = vec![make_stream(251, "OPUS", 256), make_stream(249, "OPUS", 64)];
        assert_eq!(
            pick_preferred_stream(&opus_only, &cfg(QualityPreference::Best, CodecPreference::Aac))
                .unwrap()
                .info
                .itag,
            251
        );

        // Empty slice returns None rather than panicking.
        assert!(pick_preferred_stream(
            &[],
            &cfg(QualityPreference::Best, CodecPreference::Auto)
        )
        .is_none());
    }

    #[test]
    fn parses_innertube_player_audio_streams_and_deprioritizes_he_aac() {
        let sample = json!({
            "playabilityStatus": { "status": "OK" },
            "streamingData": {
                "adaptiveFormats": [
                    {
                        "itag": 139,
                        "url": "https://cdn.example/139",
                        "mimeType": "audio/mp4; codecs=\"mp4a.40.5\"",
                        "averageBitrate": 48800,
                        "bitrate": 50152,
                        "audioSampleRate": "22050",
                        "contentLength": "1300631"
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
                        "contentLength": "3433755"
                    },
                    {
                        "itag": 137,
                        "url": "https://cdn.example/video",
                        "mimeType": "video/mp4; codecs=\"avc1.640028\""
                    }
                ]
            }
        });

        let streams = parse_innertube_player_audio_streams(&sample, "innertube-vr");
        assert_eq!(streams.len(), 2);
        assert!(streams.iter().all(|s| s.info.itag != 139));
        let opus = streams.iter().find(|s| s.info.itag == 251).expect("opus");
        assert_eq!(opus.info.codec, "OPUS");
        assert_eq!(opus.info.sample_rate, 48_000);
        assert_eq!(opus.content_length, 3_433_755);
        let aac = streams.iter().find(|s| s.info.itag == 140).expect("aac");
        assert_eq!(aac.info.codec, "AAC");
        assert_eq!(aac.info.sample_rate, 44_100);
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
}
