use crate::auth::{YTM_WEB_CLIENT_VERSION, build_web_remix_auth_headers};
use crate::config::DoNotTrackConfig;
use crate::models::{CollectionDetail, HomeShelf, LibraryData, ShelfItem, TrackItem};
use crate::plugins::do_not_track::DoNotTrackGuard;
use reqwest::Client;
use rustypipe::client::RustyPipe;
use rustypipe::model::{AlbumType, TrackType};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::time::timeout;

use super::parsers::{
    clean_ytm_track_subtitle, dedupe_artist_tracks, extract_next_radio_tracks,
    extract_tv_playlists, extract_tv_tracks, extract_web_remix_continuation,
    extract_web_remix_playlists, extract_web_remix_tracks, parse_data_api_playlist_items,
};
use super::{
    MAX_INNERTUBE_JSON_BYTES, TV_BROWSE_URL, YT_DATA_API_BASE, YTM_BROWSE_URL, YTM_LIKE_URL,
    YTM_NEXT_URL, YTM_REMOVE_LIKE_URL, best_json_thumbnail, best_thumbnail,
    extract_artist_id_from_runs, extract_text, is_valid_youtube_id, map_rp_track,
    parse_iso8601_duration, read_bounded_json_value, track_to_shelf_item,
};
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

    read_bounded_json_value(resp, MAX_INNERTUBE_JSON_BYTES)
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
    let val = read_bounded_json_value(resp, MAX_INNERTUBE_JSON_BYTES).await?;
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
    let val = read_bounded_json_value(resp, MAX_INNERTUBE_JSON_BYTES).await?;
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
    let val = read_bounded_json_value(resp, MAX_INNERTUBE_JSON_BYTES).await?;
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

    let mut val = read_bounded_json_value(resp, MAX_INNERTUBE_JSON_BYTES)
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

/// Resolve full track metadata (`title`, `artist`, `album`, `duration`, `thumbnail_url`)
/// for a validated YouTube video ID (used by `bragi://play?v={id}` deep links).
/// Falls back to a minimal playable `TrackItem` if upstream metadata times out or fails.
pub async fn fetch_track_metadata(rp: &RustyPipe, video_id: &str) -> Result<TrackItem, String> {
    if !is_valid_youtube_id(video_id) {
        return Err("Invalid YouTube video ID".into());
    }
    let q = rp.query();
    if let Ok(Ok(details)) = timeout(Duration::from_secs(6), q.music_details(video_id)).await {
        let mut item = map_rp_track(&details.track);
        if item.video_id.is_empty() {
            item.video_id = video_id.to_string();
        }
        if !item.title.trim().is_empty() {
            return Ok(item);
        }
    }
    Ok(TrackItem {
        video_id: video_id.to_string(),
        title: "YouTube Music Track".into(),
        artist: "YouTube Music".into(),
        artist_id: None,
        album: None,
        album_id: None,
        duration_secs: 0,
        thumbnail_url: format!("https://i.ytimg.com/vi/{video_id}/hqdefault.jpg"),
    })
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
                if let Ok(val) = read_bounded_json_value(resp, MAX_INNERTUBE_JSON_BYTES).await {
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
