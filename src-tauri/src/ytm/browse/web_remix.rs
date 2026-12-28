use crate::auth::{YTM_WEB_CLIENT_VERSION, build_web_remix_auth_headers};
use crate::config::DoNotTrackConfig;
use crate::models::{HomeShelf, ShelfItem, TrackItem};
use crate::net::{MAX_INNERTUBE_JSON_BYTES, read_bounded_json};
use crate::plugins::do_not_track::DoNotTrackGuard;
use crate::ytm::parsers::{
    clean_ytm_track_subtitle, extract_next_radio_tracks_for_seed, extract_web_remix_continuation,
    extract_web_remix_playlists, extract_web_remix_tracks,
};
use crate::ytm::{
    YTM_BROWSE_URL, YTM_LIKE_URL, YTM_REMOVE_LIKE_URL, best_json_thumbnail,
    extract_artist_id_from_runs, extract_music_thumbnail, is_valid_youtube_id,
};
use reqwest::Client;
use serde_json::{Value, json};
use std::time::Duration;

/// Execute a `music.youtube.com` (`WEB_REMIX`) `/browse` request, optionally authenticated with `SAPISIDHASH` cookies.
pub(super) async fn web_remix_browse(
    http: &Client,
    cookie: Option<&str>,
    browse_id: Option<&str>,
    continuation: Option<&str>,
    dnt_cfg: Option<&DoNotTrackConfig>,
    dnt_guard: Option<&DoNotTrackGuard>,
) -> Result<Value, String> {
    web_remix_browse_with_visitor(
        http,
        cookie,
        browse_id,
        continuation,
        None,
        dnt_cfg,
        dnt_guard,
    )
    .await
}

async fn web_remix_browse_with_visitor(
    http: &Client,
    cookie: Option<&str>,
    browse_id: Option<&str>,
    continuation: Option<&str>,
    visitor_data: Option<&str>,
    dnt_cfg: Option<&DoNotTrackConfig>,
    dnt_guard: Option<&DoNotTrackGuard>,
) -> Result<Value, String> {
    let url = if let Some(ctoken) = continuation {
        format!(
            "https://music.youtube.com/youtubei/v1/browse?ctoken={}&continuation={}&type=next&prettyPrint=false",
            url::form_urlencoded::byte_serialize(ctoken.as_bytes()).collect::<String>(),
            url::form_urlencoded::byte_serialize(ctoken.as_bytes()).collect::<String>(),
        )
    } else {
        YTM_BROWSE_URL.to_string()
    };

    web_remix_browse_to_url_inner(
        http,
        &url,
        cookie,
        browse_id,
        continuation,
        visitor_data,
        dnt_cfg,
        dnt_guard,
    )
    .await
}

#[cfg(test)]
pub(super) async fn web_remix_browse_to_url(
    http: &Client,
    url: &str,
    cookie: Option<&str>,
    browse_id: Option<&str>,
    continuation: Option<&str>,
    dnt_cfg: Option<&DoNotTrackConfig>,
    dnt_guard: Option<&DoNotTrackGuard>,
) -> Result<Value, String> {
    web_remix_browse_to_url_inner(
        http,
        url,
        cookie,
        browse_id,
        continuation,
        None,
        dnt_cfg,
        dnt_guard,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn web_remix_browse_to_url_inner(
    http: &Client,
    url: &str,
    cookie: Option<&str>,
    browse_id: Option<&str>,
    continuation: Option<&str>,
    visitor_data: Option<&str>,
    dnt_cfg: Option<&DoNotTrackConfig>,
    dnt_guard: Option<&DoNotTrackGuard>,
) -> Result<Value, String> {
    let mut client = json!({
        "clientName": "WEB_REMIX",
        "clientVersion": YTM_WEB_CLIENT_VERSION,
        "hl": "en",
        "gl": "US"
    });
    if let Some(vd) = visitor_data.filter(|s| !s.is_empty()) {
        client["visitorData"] = json!(vd);
    }
    let mut body = json!({
        "context": {
            "client": client
        }
    });
    if let Some(bid) = browse_id {
        body["browseId"] = json!(bid);
    }
    if let Some(ctoken) = continuation {
        body["continuation"] = json!(ctoken);
    }

    let mut req = http.post(url);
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

    let mut val: Value = read_bounded_json(resp, MAX_INNERTUBE_JSON_BYTES)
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

pub(super) async fn fetch_web_remix_paginated_tracks(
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

pub(super) async fn fetch_web_remix_saved_playlists(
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

const MAX_HOME_PAGES: usize = 4;
const HOME_CONTINUATION_TIMEOUT: Duration = Duration::from_secs(4);

pub(super) async fn fetch_web_remix_home(
    http: &Client,
    cookie: Option<&str>,
    dnt_cfg: &DoNotTrackConfig,
    dnt_guard: &DoNotTrackGuard,
) -> Result<Vec<HomeShelf>, String> {
    let first = web_remix_browse(
        http,
        cookie,
        Some("FEmusic_home"),
        None,
        Some(dnt_cfg),
        Some(dnt_guard),
    )
    .await?;

    let visitor_data = first
        .pointer("/responseContext/visitorData")
        .and_then(|v| v.as_str())
        .map(str::to_string);

    let mut shelves = parse_web_remix_home_shelves(&first)?;
    let mut next_token = extract_web_remix_home_continuation(&first);

    for _ in 1..MAX_HOME_PAGES {
        let Some(token) = next_token.take() else {
            break;
        };
        let Ok(Ok(page)) = tokio::time::timeout(
            HOME_CONTINUATION_TIMEOUT,
            web_remix_browse_with_visitor(
                http,
                cookie,
                None,
                Some(&token),
                visitor_data.as_deref(),
                Some(dnt_cfg),
                Some(dnt_guard),
            ),
        )
        .await
        else {
            break;
        };

        let Ok(page_shelves) = parse_web_remix_home_shelves(&page) else {
            break;
        };
        let before = shelves.len();
        for s in page_shelves {
            if !shelves
                .iter()
                .any(|existing| existing.title.eq_ignore_ascii_case(&s.title))
            {
                shelves.push(s);
            }
        }
        next_token = extract_web_remix_home_continuation(&page);
        if shelves.len() == before && next_token.is_none() {
            break;
        }
    }

    Ok(shelves)
}

fn extract_web_remix_home_continuation(json: &Value) -> Option<String> {
    json.pointer(
        "/contents/singleColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/continuations/0/nextContinuationData/continuation",
    )
    .or_else(|| {
        json.pointer(
            "/continuationContents/sectionListContinuation/continuations/0/nextContinuationData/continuation",
        )
    })
    .and_then(|v| v.as_str())
    .filter(|s| !s.is_empty())
    .map(str::to_string)
}

pub(super) fn parse_web_remix_home_shelves(json: &Value) -> Result<Vec<HomeShelf>, String> {
    let sections = json
        .pointer("/contents/singleColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents")
        .or_else(|| json.pointer("/continuationContents/sectionListContinuation/contents"))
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
        let mut responsive_row_count = 0usize;
        let mut card_count = 0usize;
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
                let thumb = extract_music_thumbnail(card);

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
                    card_count += 1;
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
                    card_count += 1;
                } else if let Some(playlist_id) = card
                    .pointer("/navigationEndpoint/watchPlaylistEndpoint/playlistId")
                    .and_then(|v| v.as_str())
                    .filter(|id| is_valid_youtube_id(id))
                {
                    items.push(ShelfItem {
                        id: playlist_id.to_string(),
                        title: item_title,
                        subtitle: item_sub,
                        thumbnail_url: thumb,
                        kind: "playlist".into(),
                        video_id: None,
                        duration_secs: None,
                        artist_id: sub_artist_id,
                    });
                    card_count += 1;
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
                let thumb = extract_music_thumbnail(row);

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
                    responsive_row_count += 1;
                }
            }
        }

        if !items.is_empty() {
            let layout = if responsive_row_count > 0 && card_count == 0 {
                Some("track_list".into())
            } else {
                None
            };
            shelves.push(HomeShelf {
                title,
                subtitle,
                items,
                layout,
            });
        }
    }

    Ok(shelves)
}

pub(super) fn build_radio_up_next_body(video_id: &str) -> Value {
    json!({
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
    })
}

pub(super) fn exclude_radio_seed_track(
    mut tracks: Vec<TrackItem>,
    seed_video_id: &str,
) -> Vec<TrackItem> {
    tracks.retain(|t| t.video_id != seed_video_id);
    tracks
}

pub(super) async fn fetch_web_remix_radio_at(
    http: &Client,
    url: &str,
    ytm_cookie: Option<&str>,
    video_id: &str,
) -> Option<Vec<TrackItem>> {
    let body = build_radio_up_next_body(video_id);

    let mut req = http.post(url);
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
        && resp.status().is_success()
        && let Ok(val) = read_bounded_json::<Value>(resp, MAX_INNERTUBE_JSON_BYTES).await
    {
        let mut tracks = Vec::new();
        extract_next_radio_tracks_for_seed(&val, Some(video_id), &mut tracks, 28);
        let tracks = exclude_radio_seed_track(tracks, video_id);
        if !tracks.is_empty() {
            return Some(tracks);
        }
    }
    None
}
