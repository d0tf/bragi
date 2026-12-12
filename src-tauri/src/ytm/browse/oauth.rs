use crate::models::{ShelfItem, TrackItem};
use crate::net::{MAX_INNERTUBE_JSON_BYTES, read_bounded_json};
use crate::ytm::parsers::{extract_tv_playlists, extract_tv_tracks, parse_data_api_playlist_items};
use crate::ytm::{TV_BROWSE_URL, YT_DATA_API_BASE, is_valid_youtube_id, parse_iso8601_duration};
use reqwest::Client;
use serde_json::{Value, json};

/// Execute an authenticated `TVHTML5` InnerTube `/browse` request using the OAuth Bearer token.
pub(super) async fn tv_browse(
    http: &Client,
    access_token: &str,
    browse_id: &str,
) -> Result<Value, String> {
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

    read_bounded_json(resp, MAX_INNERTUBE_JSON_BYTES)
        .await
        .map_err(|e| format!("TVHTML5 browse JSON error: {e}"))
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
    let val: Value = read_bounded_json(resp, MAX_INNERTUBE_JSON_BYTES).await?;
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
pub(super) async fn fetch_data_api_playlist_tracks(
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
    let val: Value = read_bounded_json(resp, MAX_INNERTUBE_JSON_BYTES).await?;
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
    let val: Value = read_bounded_json(resp, MAX_INNERTUBE_JSON_BYTES).await?;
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

pub(super) struct OauthLibraryParts {
    pub(super) liked_tracks: Vec<TrackItem>,
    pub(super) playlists: Vec<ShelfItem>,
    pub(super) history: Vec<TrackItem>,
    pub(super) diagnostics: Vec<String>,
}

/// Dual-path OAuth library sync (`TVHTML5` InnerTube + YouTube Data API v3)
/// so signed-in users get their real Liked Songs, Saved Playlists (including private), and History.
pub(super) async fn fetch_oauth_library_parts(
    http: &Client,
    access_token: &str,
) -> OauthLibraryParts {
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
    if liked_tracks.is_empty()
        && let Ok(tracks) = api_lm
    {
        liked_tracks = tracks;
    }
    if liked_tracks.is_empty()
        && let Ok(val) = tv_ll
    {
        extract_tv_tracks(&val, &mut liked_tracks, 50);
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
