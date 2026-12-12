use super::oauth::{fetch_data_api_playlist_tracks, tv_browse};
use super::web_remix::{fetch_web_remix_paginated_tracks, web_remix_browse};
use crate::models::{CollectionDetail, ShelfItem, TrackItem};
use crate::ytm::parsers::{
    clean_ytm_track_subtitle, dedupe_artist_tracks, extract_tv_tracks, extract_web_remix_tracks,
};
use crate::ytm::{
    best_json_thumbnail, best_thumbnail, extract_text, is_valid_youtube_id, map_rp_track,
};
use reqwest::Client;
use rustypipe::client::RustyPipe;
use rustypipe::model::{AlbumType, TrackType};
use std::time::Duration;
use tokio::time::timeout;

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

pub(super) fn classify_artist_release_shelf_item(
    id: String,
    name: String,
    album_type: AlbumType,
    year: Option<u32>,
    thumbnail_url: String,
    artist_id: &str,
) -> (bool, ShelfItem) {
    let type_label = match album_type {
        AlbumType::Album => "Album",
        AlbumType::Ep => "EP",
        AlbumType::Single => "Single",
        _ => "Release",
    };
    let sub = match year {
        Some(yr) => format!("{type_label} · {yr}"),
        None => type_label.to_string(),
    };
    let item = ShelfItem {
        id,
        title: name,
        subtitle: sub,
        thumbnail_url,
        kind: "album".into(),
        video_id: None,
        duration_secs: None,
        artist_id: Some(artist_id.to_string()),
    };
    (album_type == AlbumType::Album, item)
}

fn split_artist_discography(
    artist_id: &str,
    releases: &[rustypipe::model::AlbumItem],
) -> (Vec<ShelfItem>, Vec<ShelfItem>) {
    let mut albums = Vec::new();
    let mut singles = Vec::new();
    for a in releases {
        let (is_album, item) = classify_artist_release_shelf_item(
            a.id.clone(),
            a.name.clone(),
            a.album_type,
            a.year.map(u32::from),
            best_thumbnail(&a.cover),
            artist_id,
        );
        if is_album {
            albums.push(item);
        } else {
            singles.push(item);
        }
    }
    (albums, singles)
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
            if let Ok(Ok(album)) = timeout(Duration::from_secs(7), q.music_album(id)).await
                && (!album.tracks.is_empty() || !album.name.is_empty())
            {
                let subtitle = album
                    .artists
                    .iter()
                    .map(|a| a.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                let cover = best_thumbnail(&album.cover);
                let mut tracks: Vec<TrackItem> = album.tracks.iter().map(map_rp_track).collect();
                for t in &mut tracks {
                    if t.thumbnail_url.is_empty() {
                        t.thumbnail_url = cover.clone();
                    }
                    if t.album.is_none() {
                        t.album = Some(album.name.clone());
                    }
                }
                let (description, subscriber_count, albums, singles, playlists, similar_artists) =
                    empty_collection_extras();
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
                    if let Some(cookie) = ytm_cookie
                        && let Ok(Ok((_, _, fetched))) = timeout(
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
                    if full_tracks.is_empty()
                        && let Ok(Ok(mut pl)) =
                            timeout(Duration::from_secs(6), q.music_playlist(clean_pl)).await
                    {
                        let _ =
                            timeout(Duration::from_secs(4), pl.tracks.extend_pages(&q, 1)).await;
                        full_tracks = pl.tracks.items.iter().map(map_rp_track).collect();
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
                let (albums, singles) = split_artist_discography(&artist.id, &artist.albums);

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
            if is_valid_youtube_id(id)
                && let Ok(val) =
                    web_remix_browse(http, ytm_cookie, Some(id), None, None, None).await
            {
                let title = val
                    .pointer("/header/musicImmersiveHeaderRenderer/title/runs/0/text")
                    .or_else(|| val.pointer("/header/musicVisualHeaderRenderer/title/runs/0/text"))
                    .or_else(|| val.pointer("/header/musicDetailHeaderRenderer/title/runs/0/text"))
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
                    && !tracks.is_empty()
                {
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

            // 2. Public playlist via RustyPipe
            let q = rp.query();
            if let Ok(Ok(pl)) = timeout(Duration::from_secs(8), q.music_playlist(clean_id)).await
                && !pl.tracks.items.is_empty()
            {
                let subtitle = pl
                    .channel
                    .as_ref()
                    .map(|c| c.name.clone())
                    .unwrap_or_else(|| "Playlist".into());
                let (description, subscriber_count, albums, singles, playlists, similar_artists) =
                    empty_collection_extras();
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

            // 3. Legacy OAuth fallback (Data API v3 + TVHTML5)
            if is_logged_in && let Ok(token) = rp.user_auth_access_token().await {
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

            Err("Failed to load playlist. Make sure you are signed in if this is a private playlist.".into())
        }
    }
}
