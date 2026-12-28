mod collection;
mod oauth;
mod web_remix;

pub use collection::get_collection;
pub use web_remix::{build_like_request_body, set_track_like};

use crate::config::DoNotTrackConfig;
use crate::models::{HomeShelf, LibraryData, ShelfItem, TrackItem};
use crate::plugins::do_not_track::DoNotTrackGuard;
use crate::ytm::parsers::extract_tv_tracks;
use crate::ytm::{
    YTM_NEXT_URL, best_thumbnail, is_valid_youtube_id, map_rp_track, track_to_shelf_item,
};
use oauth::{fetch_oauth_library_parts, tv_browse};
use reqwest::Client;
use rustypipe::client::RustyPipe;
use std::time::Duration;
use tokio::time::timeout;
use web_remix::{
    exclude_radio_seed_track, fetch_web_remix_home, fetch_web_remix_paginated_tracks,
    fetch_web_remix_radio_at, fetch_web_remix_saved_playlists,
};

fn build_listen_again_shelf(local_recent: &[TrackItem]) -> Option<HomeShelf> {
    if local_recent.is_empty() {
        return None;
    }
    Some(HomeShelf {
        title: "Listen Again".into(),
        subtitle: Some("Recently played in Bragi".into()),
        items: local_recent
            .iter()
            .take(12)
            .map(track_to_shelf_item)
            .collect(),
        layout: None,
    })
}

fn maybe_append_listen_again_shelf(shelves: &mut Vec<HomeShelf>, local_recent: &[TrackItem]) {
    if !shelves
        .iter()
        .any(|s| s.title.eq_ignore_ascii_case("Listen Again"))
        && let Some(shelf) = build_listen_again_shelf(local_recent)
    {
        shelves.push(shelf);
    }
}

fn merge_unique_shelves(shelves: &mut Vec<HomeShelf>, mut incoming: Vec<HomeShelf>) {
    for s in incoming.drain(..) {
        if !shelves
            .iter()
            .any(|existing| existing.title.eq_ignore_ascii_case(&s.title))
        {
            shelves.push(s);
        }
    }
}

fn should_fallback_to_public_home(shelves: &[HomeShelf]) -> bool {
    shelves.is_empty()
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

    // Signed-in WEB_REMIX path: fetch up to 4 pages of personalized FEmusic_home shelves
    // (Listen again, New releases, Forgotten favorites, Song mixes, etc.).
    // Keep Home 100% authentic to the user's YouTube Music feed and only fall back to
    // public Home + generic Charts/New Releases if FEmusic_home returned 0 shelves.
    if let Some(cookie) = ytm_cookie {
        if let Ok(Ok(mut ytm_shelves)) = timeout(
            Duration::from_secs(14),
            fetch_web_remix_home(http, Some(cookie), dnt_cfg, dnt_guard),
        )
        .await
        {
            shelves.append(&mut ytm_shelves);
        }

        if !should_fallback_to_public_home(&shelves) {
            maybe_append_listen_again_shelf(&mut shelves, local_recent);
            return shelves;
        }

        let (pub_res, charts_res, albums_res) = tokio::join!(
            timeout(
                Duration::from_secs(12),
                fetch_web_remix_home(http, None, dnt_cfg, dnt_guard)
            ),
            timeout(Duration::from_secs(8), q.music_charts(None)),
            timeout(Duration::from_secs(8), q.music_new_albums()),
        );

        maybe_append_listen_again_shelf(&mut shelves, local_recent);
        if let Ok(Ok(pub_shelves)) = pub_res {
            merge_unique_shelves(&mut shelves, pub_shelves);
        }
        append_charts_and_new_releases(&mut shelves, charts_res, albums_res);
        return shelves;
    }

    let (pub_home_res, charts_res, albums_res) = tokio::join!(
        timeout(
            Duration::from_secs(14),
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
                        layout: Some("track_list".into()),
                    });
                }
            }

            if let Some(shelf) = build_listen_again_shelf(local_recent) {
                shelves.push(shelf);
            }

            if !lib.playlists.is_empty() {
                shelves.push(HomeShelf {
                    title: "Your Playlists".into(),
                    subtitle: Some("Synced from your Google account".into()),
                    items: lib.playlists.iter().take(12).cloned().collect(),
                    layout: None,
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
                    layout: None,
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
                        layout: None,
                    });
                }
            }
        }
    } else if let Some(shelf) = build_listen_again_shelf(local_recent) {
        shelves.push(shelf);
    }

    if let Ok(Ok(ytm_shelves)) = pub_home_res {
        merge_unique_shelves(&mut shelves, ytm_shelves);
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
    let mut extras = Vec::new();
    if let Ok(Ok(charts)) = charts_res {
        if !charts.top_tracks.is_empty() {
            extras.push(HomeShelf {
                title: "Top Songs".into(),
                subtitle: Some("Popular on YouTube Music".into()),
                items: charts
                    .top_tracks
                    .iter()
                    .take(12)
                    .map(|t| track_to_shelf_item(&map_rp_track(t)))
                    .collect(),
                layout: None,
            });
        }
        if !charts.trending_tracks.is_empty() {
            extras.push(HomeShelf {
                title: "Trending Now".into(),
                subtitle: Some("Rising tracks".into()),
                items: charts
                    .trending_tracks
                    .iter()
                    .take(12)
                    .map(|t| track_to_shelf_item(&map_rp_track(t)))
                    .collect(),
                layout: None,
            });
        }
    }

    if let Ok(Ok(albums)) = albums_res
        && !albums.is_empty()
    {
        extras.push(HomeShelf {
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
            layout: None,
        });
    }
    merge_unique_shelves(shelves, extras);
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

/// Fetch YouTube Music Up Next Autoplay Radio (`RDAMVM{video_id}`) using direct `WEB_REMIX /next`
/// (personalized when signed in!) with RustyPipe fallback.
pub async fn fetch_radio_up_next(
    http: &Client,
    rp: &RustyPipe,
    ytm_cookie: Option<&str>,
    video_id: &str,
) -> Vec<TrackItem> {
    if is_valid_youtube_id(video_id)
        && let Some(tracks) =
            fetch_web_remix_radio_at(http, YTM_NEXT_URL, ytm_cookie, video_id).await
    {
        return tracks;
    }

    match rp.query().music_radio_track(video_id).await {
        Ok(pl) => exclude_radio_seed_track(
            pl.items.iter().take(25).map(map_rp_track).collect(),
            video_id,
        ),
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
        if liked_tracks.is_empty()
            && let Ok(mut pl) = rp.query().music_liked_tracks().await
        {
            let _ = pl.tracks.extend_pages(&rp.query(), 10).await;
            liked_tracks = pl.tracks.items.iter().map(map_rp_track).collect();
        }

        let mut playlists = playlists_res.unwrap_or_default();
        if playlists.is_empty()
            && let Ok(mut saved) = rp.query().music_saved_playlists().await
        {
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

        let mut history = history_res.map(|(_, _, t)| t).unwrap_or_default();
        if history.is_empty()
            && let Ok(hist) = rp.query().music_history().await
        {
            history = hist.items.iter().map(|h| map_rp_track(&h.item)).collect();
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
    use super::collection::classify_artist_release_shelf_item;
    use super::web_remix::{
        build_radio_up_next_body, exclude_radio_seed_track, fetch_web_remix_radio_at,
        parse_web_remix_home_shelves, web_remix_browse_to_url,
    };
    use super::*;
    use rustypipe::model::AlbumType;
    use serde_json::json;

    fn mk_track(id: &str, title: &str) -> TrackItem {
        TrackItem {
            video_id: id.into(),
            title: title.into(),
            artist: "Artist".into(),
            artist_id: None,
            album: None,
            album_id: None,
            duration_secs: 180,
            thumbnail_url: "https://i.ytimg.com/vi/abc/hqdefault.jpg".into(),
        }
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
    fn shelf_merge_deduplicates_listen_again_and_gates_public_fallback() {
        let recent: Vec<TrackItem> = (0..15)
            .map(|i| mk_track(&format!("vid_{i}"), &format!("Track {i}")))
            .collect();

        // Empty shelves -> triggers public fallback and appends Listen Again (capped at 12)
        let mut empty_shelves = Vec::new();
        assert!(should_fallback_to_public_home(&empty_shelves));
        maybe_append_listen_again_shelf(&mut empty_shelves, &recent);
        assert!(!should_fallback_to_public_home(&empty_shelves));
        assert_eq!(empty_shelves.len(), 1);
        assert_eq!(empty_shelves[0].title, "Listen Again");
        assert_eq!(empty_shelves[0].items.len(), 12);

        // Existing "listen again" (case-insensitive) suppresses duplicate shelf
        let mut with_existing = vec![HomeShelf {
            title: "listen again".into(),
            subtitle: Some("From YTM".into()),
            items: Vec::new(),
            layout: None,
        }];
        maybe_append_listen_again_shelf(&mut with_existing, &recent);
        assert_eq!(with_existing.len(), 1);
        assert_eq!(with_existing[0].subtitle.as_deref(), Some("From YTM"));

        // Merging incoming public shelves skips case-insensitive duplicates
        merge_unique_shelves(
            &mut with_existing,
            vec![
                HomeShelf {
                    title: "Listen Again".into(),
                    subtitle: None,
                    items: Vec::new(),
                    layout: None,
                },
                HomeShelf {
                    title: "Quick Picks".into(),
                    subtitle: None,
                    items: Vec::new(),
                    layout: None,
                },
            ],
        );
        assert_eq!(with_existing.len(), 2);
        assert_eq!(with_existing[1].title, "Quick Picks");
    }

    #[test]
    fn artist_release_classifier_splits_albums_from_eps_and_singles() {
        let releases = [
            ("alb1", "Full Album", AlbumType::Album, Some(2024)),
            ("ep1", "Mini EP", AlbumType::Ep, Some(2023)),
            ("sng1", "Lead Single", AlbumType::Single, None),
            ("rel1", "Live Cut", AlbumType::Audiobook, Some(2021)),
        ];
        let mut albums = Vec::new();
        let mut singles = Vec::new();
        for (id, name, kind, year) in releases {
            let (is_album, item) = classify_artist_release_shelf_item(
                id.into(),
                name.into(),
                kind,
                year,
                String::new(),
                "UC_ARTIST_1",
            );
            if is_album {
                albums.push(item);
            } else {
                singles.push(item);
            }
        }

        assert_eq!(albums.len(), 1);
        assert_eq!(albums[0].id, "alb1");
        assert_eq!(albums[0].subtitle, "Album · 2024");
        assert_eq!(albums[0].artist_id.as_deref(), Some("UC_ARTIST_1"));

        assert_eq!(singles.len(), 3);
        assert_eq!(singles[0].subtitle, "EP · 2023");
        assert_eq!(singles[1].subtitle, "Single");
        assert_eq!(singles[2].subtitle, "Release · 2021");
    }

    #[test]
    fn parse_web_remix_home_shelves_parses_cards_and_track_rows() {
        let payload = json!({
            "contents": {
                "singleColumnBrowseResultsRenderer": {
                    "tabs": [{
                        "tabRenderer": {
                            "content": {
                                "sectionListRenderer": {
                                    "contents": [
                                        {
                                            "musicCarouselShelfRenderer": {
                                                "header": {
                                                    "musicCarouselShelfBasicHeaderRenderer": {
                                                        "title": { "runs": [{ "text": "Quick picks" }] },
                                                        "strapline": { "runs": [{ "text": "START RADIO" }] }
                                                    }
                                                },
                                                "contents": [
                                                    {
                                                        "musicResponsiveListItemRenderer": {
                                                            "playlistItemData": { "videoId": "vid_track_1" },
                                                            "flexColumns": [
                                                                { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "Helvegen" }] } } },
                                                                { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "Wardruna" }, { "text": " • 12M plays" }] } } }
                                                            ],
                                                            "thumbnail": { "musicThumbnailRenderer": { "thumbnail": { "thumbnails": [{ "url": "https://i.ytimg.com/vi/vid_track_1/hqdefault.jpg" }] } } }
                                                        }
                                                    },
                                                    {
                                                        "musicTwoRowItemRenderer": {
                                                            "title": { "runs": [{ "text": "Runaljod" }] },
                                                            "subtitle": { "runs": [{ "text": "Album • Wardruna" }] },
                                                            "navigationEndpoint": { "browseEndpoint": { "browseId": "MPREb_abc123" } }
                                                        }
                                                    },
                                                    {
                                                        "musicTwoRowItemRenderer": {
                                                            "title": { "runs": [{ "text": "Wardruna" }] },
                                                            "subtitle": { "runs": [{ "text": "Artist" }] },
                                                            "navigationEndpoint": { "browseEndpoint": { "browseId": "UC1234567890" } }
                                                        }
                                                    }
                                                ]
                                            }
                                        }
                                    ]
                                }
                            }
                        }
                    }]
                }
            }
        });

        let shelves = parse_web_remix_home_shelves(&payload).expect("home shelves should parse");
        assert_eq!(shelves.len(), 1);
        assert_eq!(shelves[0].title, "Quick picks");
        assert_eq!(shelves[0].subtitle.as_deref(), Some("START RADIO"));
        assert_eq!(shelves[0].items.len(), 3);
        assert_eq!(shelves[0].items[0].kind, "track");
        assert_eq!(shelves[0].items[0].video_id.as_deref(), Some("vid_track_1"));
        assert_eq!(shelves[0].items[1].kind, "album");
        assert_eq!(shelves[0].items[2].kind, "artist");
        assert_eq!(shelves[0].layout, None);

        // Continuation page payload with Forgotten favorites (including watchPlaylistEndpoint mix)
        // and Song mixes (pure musicResponsiveListItemRenderer -> layout: "track_list")
        let continuation_payload = json!({
            "continuationContents": {
                "sectionListContinuation": {
                    "contents": [
                        {
                            "musicCarouselShelfRenderer": {
                                "header": {
                                    "musicCarouselShelfBasicHeaderRenderer": {
                                        "title": { "runs": [{ "text": "Forgotten favorites" }] }
                                    }
                                },
                                "contents": [
                                    {
                                        "musicTwoRowItemRenderer": {
                                            "title": { "runs": [{ "text": "Archive Mix" }] },
                                            "subtitle": { "runs": [{ "text": "Mix • YouTube Music" }] },
                                            "navigationEndpoint": {
                                                "watchPlaylistEndpoint": { "playlistId": "RDTMAK5uy_archive123" }
                                            }
                                        }
                                    }
                                ]
                            }
                        },
                        {
                            "musicCarouselShelfRenderer": {
                                "header": {
                                    "musicCarouselShelfBasicHeaderRenderer": {
                                        "title": { "runs": [{ "text": "Song mixes" }] }
                                    }
                                },
                                "contents": [
                                    {
                                        "musicResponsiveListItemRenderer": {
                                            "playlistItemData": { "videoId": "mixVid001" },
                                            "flexColumns": [
                                                { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "Money Twërk" }] } } },
                                                { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "Yeat" }, { "text": " • 23M plays" }] } } }
                                            ]
                                        }
                                    }
                                ]
                            }
                        }
                    ]
                }
            }
        });
        let cont_shelves =
            parse_web_remix_home_shelves(&continuation_payload).expect("continuation should parse");
        assert_eq!(cont_shelves.len(), 2);
        assert_eq!(cont_shelves[0].title, "Forgotten favorites");
        assert_eq!(cont_shelves[0].layout, None);
        assert_eq!(cont_shelves[0].items[0].kind, "playlist");
        assert_eq!(cont_shelves[0].items[0].id, "RDTMAK5uy_archive123");
        assert_eq!(cont_shelves[1].title, "Song mixes");
        assert_eq!(cont_shelves[1].layout.as_deref(), Some("track_list"));
        assert_eq!(
            cont_shelves[1].items[0].video_id.as_deref(),
            Some("mixVid001")
        );
    }

    #[test]
    fn radio_seed_exclusion_removes_seed_and_preserves_order() {
        let tracks = vec![
            mk_track("seed_vid", "Seed"),
            mk_track("next_1", "Next One"),
            mk_track("next_2", "Next Two"),
        ];
        let filtered = exclude_radio_seed_track(tracks, "seed_vid");
        let ids: Vec<&str> = filtered.iter().map(|t| t.video_id.as_str()).collect();
        assert_eq!(ids, vec!["next_1", "next_2"]);

        let body = build_radio_up_next_body("seed_vid");
        assert_eq!(
            body.get("playlistId").and_then(|v| v.as_str()),
            Some("RDAMVMseed_vid")
        );
    }

    #[tokio::test]
    async fn web_remix_browse_and_radio_loopback_prune_ads_and_exclude_seed() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback listener");
        let addr = listener.local_addr().expect("listener addr");

        let server = tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut req_buf = Vec::with_capacity(2048);
                let mut chunk = [0u8; 1024];
                loop {
                    let n = match socket.read(&mut chunk).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => n,
                    };
                    req_buf.extend_from_slice(&chunk[..n]);
                    if req_buf.windows(4).any(|w| w == b"\r\n\r\n") && req_buf.len() >= 100 {
                        break;
                    }
                }
                let req = String::from_utf8_lossy(&req_buf);
                let body = if req.starts_with("POST /browse ") {
                    assert!(req.to_ascii_lowercase().contains("dnt: 1"));
                    json!({
                        "playerAds": [1],
                        "adPlacements": [{ "id": "ad1" }],
                        "ok": true
                    })
                    .to_string()
                } else if req.starts_with("POST /next ") {
                    json!({
                        "contents": {
                            "singleColumnMusicWatchNextResultsRenderer": {
                                "tabbedRenderer": {
                                    "watchNextTabbedResultsRenderer": {
                                        "tabs": [{
                                            "tabRenderer": {
                                                "content": {
                                                    "musicQueueRenderer": {
                                                        "content": {
                                                            "playlistPanelRenderer": {
                                                                "contents": [
                                                                    {
                                                                        "playlistPanelVideoWrapperRenderer": {
                                                                            "primaryRenderer": {
                                                                                "playlistPanelVideoRenderer": {
                                                                                    "videoId": "dQw4w9WgXcQ",
                                                                                    "title": { "runs": [{ "text": "Seed Track (Official Video)" }] },
                                                                                    "longBylineText": { "runs": [{ "text": "Seed Artist" }] },
                                                                                    "lengthText": { "simpleText": "3:32" },
                                                                                    "navigationEndpoint": {
                                                                                        "watchEndpoint": {
                                                                                            "watchEndpointMusicSupportedConfigs": {
                                                                                                "watchEndpointMusicConfig": {
                                                                                                    "musicVideoType": "MUSIC_VIDEO_TYPE_OMV"
                                                                                                }
                                                                                            }
                                                                                        }
                                                                                    }
                                                                                }
                                                                            },
                                                                            "counterpart": [{
                                                                                "counterpartRenderer": {
                                                                                    "playlistPanelVideoRenderer": {
                                                                                        "videoId": "seed_atv_01",
                                                                                        "title": { "runs": [{ "text": "Seed Track" }] },
                                                                                        "longBylineText": { "runs": [{ "text": "Seed Artist" }] },
                                                                                        "lengthText": { "simpleText": "3:30" },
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
                                                                                }
                                                                            }]
                                                                        }
                                                                    },
                                                                    {
                                                                        "playlistPanelVideoWrapperRenderer": {
                                                                            "primaryRenderer": {
                                                                                "playlistPanelVideoRenderer": {
                                                                                    "videoId": "DJCB1ZlseJ8",
                                                                                    "title": { "runs": [{ "text": "Show Me How" }] },
                                                                                    "shortBylineText": { "runs": [{ "text": "Men I Trust" }] },
                                                                                    "longBylineText": {
                                                                                        "runs": [
                                                                                            {
                                                                                                "text": "Men I Trust",
                                                                                                "navigationEndpoint": {
                                                                                                    "browseEndpoint": { "browseId": "UCaPOa_Tg0TThuYSVtUEXb8g" }
                                                                                                }
                                                                                            },
                                                                                            { "text": " • " },
                                                                                            {
                                                                                                "text": "Show Me How",
                                                                                                "navigationEndpoint": {
                                                                                                    "browseEndpoint": { "browseId": "MPREb_showmehow1" }
                                                                                                }
                                                                                            }
                                                                                        ]
                                                                                    },
                                                                                    "lengthText": { "simpleText": "3:36" },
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
                                                                                        "videoId": "OZRYzH0Q0pU",
                                                                                        "title": { "runs": [{ "text": "Show Me How (Garage Session)" }] },
                                                                                        "shortBylineText": { "runs": [{ "text": "Men I Trust" }] },
                                                                                        "lengthText": { "simpleText": "3:43" },
                                                                                        "navigationEndpoint": {
                                                                                            "watchEndpoint": {
                                                                                                "watchEndpointMusicSupportedConfigs": {
                                                                                                    "watchEndpointMusicConfig": {
                                                                                                        "musicVideoType": "MUSIC_VIDEO_TYPE_OMV"
                                                                                                    }
                                                                                                }
                                                                                            }
                                                                                        }
                                                                                    }
                                                                                }
                                                                            }]
                                                                        }
                                                                    },
                                                                    {
                                                                        "playlistPanelVideoRenderer": {
                                                                            "videoId": "next_track_99",
                                                                            "title": { "runs": [{ "text": "Up Next Track" }] },
                                                                            "longBylineText": { "runs": [{ "text": "Next Artist" }] },
                                                                            "lengthText": { "simpleText": "2:45" }
                                                                        }
                                                                    }
                                                                ]
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                        }]
                                    }
                                }
                            }
                        }
                    })
                    .to_string()
                } else {
                    "{}".to_string()
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(resp.as_bytes()).await;
                let _ = socket.shutdown().await;
            }
        });

        let client = reqwest::Client::builder()
            .no_proxy()
            .build()
            .expect("build loopback client");
        let dnt_cfg = DoNotTrackConfig::default();
        let dnt_guard = DoNotTrackGuard::new();

        let browse_val = web_remix_browse_to_url(
            &client,
            &format!("http://{addr}/browse"),
            None,
            Some("FEmusic_home"),
            None,
            Some(&dnt_cfg),
            Some(&dnt_guard),
        )
        .await
        .expect("loopback browse should succeed");
        assert_eq!(browse_val.get("ok"), Some(&json!(true)));
        assert!(browse_val.get("playerAds").is_none());
        assert!(browse_val.get("adPlacements").is_none());
        assert_eq!(dnt_guard.stats().ads_pruned, 2);

        let radio =
            fetch_web_remix_radio_at(&client, &format!("http://{addr}/next"), None, "dQw4w9WgXcQ")
                .await
                .expect("loopback radio should return non-seed tracks");
        assert_eq!(radio.len(), 2);
        assert_eq!(radio[0].video_id, "DJCB1ZlseJ8");
        assert_eq!(radio[0].title, "Show Me How");
        assert_eq!(
            radio[0].artist_id.as_deref(),
            Some("UCaPOa_Tg0TThuYSVtUEXb8g")
        );
        assert_eq!(radio[0].album.as_deref(), Some("Show Me How"));
        assert_eq!(radio[0].album_id.as_deref(), Some("MPREb_showmehow1"));
        assert_eq!(radio[1].video_id, "next_track_99");

        server.abort();
    }
}
