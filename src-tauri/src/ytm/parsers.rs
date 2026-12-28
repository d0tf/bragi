use crate::models::{ShelfItem, TrackItem};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

use super::{
    best_json_thumbnail, extract_artist_id_from_runs, extract_music_thumbnail, extract_text,
    is_valid_youtube_id, parse_duration_text,
};

/// Recursively extract track tiles (`tileRenderer`, `gridVideoRenderer`, `playlistVideoRenderer`, `videoRenderer`)
/// from any `TVHTML5` browse JSON response.
pub fn extract_tv_tracks(val: &Value, out: &mut Vec<TrackItem>, limit: usize) {
    if out.len() >= limit {
        return;
    }
    let mut seen: HashSet<String> = out.iter().map(|t| t.video_id.clone()).collect();
    extract_tv_tracks_inner(val, out, &mut seen, limit);
}

fn extract_tv_tracks_inner(
    val: &Value,
    out: &mut Vec<TrackItem>,
    seen: &mut HashSet<String>,
    limit: usize,
) {
    if out.len() >= limit {
        return;
    }
    match val {
        Value::Object(map) => {
            if let Some(tile) = map.get("tileRenderer")
                && let Some(vid) = tile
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
                if !title.is_empty() && seen.insert(vid.to_string()) {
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

            for key in [
                "playlistVideoRenderer",
                "gridVideoRenderer",
                "videoRenderer",
            ] {
                if let Some(vr) = map.get(key)
                    && let Some(vid) = vr.get("videoId").and_then(|v| v.as_str())
                {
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
                    if !title.is_empty() && seen.insert(vid.to_string()) {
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

            for child in map.values() {
                if out.len() >= limit {
                    break;
                }
                extract_tv_tracks_inner(child, out, seen, limit);
            }
        }
        Value::Array(arr) => {
            for item in arr {
                if out.len() >= limit {
                    break;
                }
                extract_tv_tracks_inner(item, out, seen, limit);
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
    let mut seen: HashSet<String> = out.iter().map(|p| p.id.clone()).collect();
    extract_tv_playlists_inner(val, out, &mut seen, limit);
}

fn extract_tv_playlists_inner(
    val: &Value,
    out: &mut Vec<ShelfItem>,
    seen: &mut HashSet<String>,
    limit: usize,
) {
    if out.len() >= limit {
        return;
    }
    match val {
        Value::Object(map) => {
            if let Some(tile) = map.get("tileRenderer")
                && let Some(browse_id) = tile
                    .pointer("/onSelectCommand/browseEndpoint/browseId")
                    .and_then(|v| v.as_str())
                && (browse_id.starts_with("VL") || browse_id.starts_with("PL"))
            {
                let clean_id = browse_id.strip_prefix("VL").unwrap_or(browse_id);
                let title = extract_text(tile.pointer("/metadata/tileMetadataRenderer/title"));
                let subtitle = tile
                            .pointer("/metadata/tileMetadataRenderer/lines/0/lineRenderer/items/0/lineItemRenderer/text")
                            .map(|v| extract_text(Some(v)))
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| "Playlist".into());
                let thumb = best_json_thumbnail(
                    tile.pointer("/header/tileHeaderRenderer/thumbnail/thumbnails")
                        .unwrap_or(&Value::Null),
                );
                if !title.is_empty() && clean_id != "WL" && seen.insert(clean_id.to_string()) {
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
            if let Some(pl) = map
                .get("gridPlaylistRenderer")
                .or_else(|| map.get("playlistRenderer"))
                && let Some(pid) = pl.get("playlistId").and_then(|v| v.as_str())
            {
                let title = extract_text(pl.get("title"));
                let count = extract_text(pl.get("videoCountText"));
                let thumb = best_json_thumbnail(
                    pl.pointer("/thumbnail/thumbnails")
                        .or_else(|| pl.pointer("/thumbnails/0/thumbnails"))
                        .unwrap_or(&Value::Null),
                );
                if !title.is_empty() && seen.insert(pid.to_string()) {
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
            for child in map.values() {
                if out.len() >= limit {
                    break;
                }
                extract_tv_playlists_inner(child, out, seen, limit);
            }
        }
        Value::Array(arr) => {
            for item in arr {
                if out.len() >= limit {
                    break;
                }
                extract_tv_playlists_inner(item, out, seen, limit);
            }
        }
        _ => {}
    }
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

pub(super) fn normalize_track_key(s: &str) -> String {
    s.trim()
        .to_lowercase()
        .replace('\u{2019}', "'")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn is_musical_variant_tag(inner_lower: &str) -> bool {
    const VARIANT_KEYWORDS: &[&str] = &[
        "slowed",
        "sped up",
        "speed up",
        "remix",
        "live",
        "acoustic",
        "instrumental",
        "nightcore",
        "reverb",
        "chopped",
        "screwed",
        "cover",
        "karaoke",
        "demo",
        "unplugged",
        "orchestral",
        "extended",
        "vip",
        "edit",
        "mix",
        "version",
        "pt.",
        "part ",
    ];
    VARIANT_KEYWORDS.iter().any(|kw| inner_lower.contains(kw))
}

fn is_noise_bracket_tag(inner_lower: &str) -> bool {
    if is_musical_variant_tag(inner_lower) {
        return false;
    }
    const NOISE_PREFIXES: &[&str] = &[
        "feat.",
        "feat ",
        "ft.",
        "ft ",
        "featuring ",
        "with ",
        "prod.",
    ];
    if NOISE_PREFIXES.iter().any(|p| inner_lower.starts_with(p)) {
        return true;
    }
    const NOISE_KEYWORDS: &[&str] = &[
        "official",
        "audio",
        "music video",
        "video",
        "lyric",
        "visualizer",
        "visualiser",
        "remaster",
        "explicit",
        "clean",
        "topic",
        "premiere",
        "full song",
        "clip",
        "4k",
        "hd",
        "hq",
        "mv",
        "m/v",
    ];
    NOISE_KEYWORDS.iter().any(|kw| inner_lower.contains(kw))
}

fn clean_word_alnum(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_space = true;
    for ch in s.chars() {
        if ch.is_alphanumeric() {
            out.push(ch);
            prev_space = false;
        } else if !prev_space {
            out.push(' ');
            prev_space = true;
        }
    }
    out.trim().to_string()
}

/// Extract normalized artist credit tokens (handling `,`, `&`, `•`, `·`, `feat.`, `ft.`, `x`, `and`, `with`,
/// and stripping `" - Topic"` / `"VEVO"` suffixes).
pub(super) fn artist_tokens(raw_artist: &str) -> Vec<String> {
    let mut s = normalize_track_key(raw_artist);
    for suffix in [" - topic", " vevo", " official"] {
        if let Some(stripped) = s.strip_suffix(suffix) {
            s = stripped.trim().to_string();
        }
    }
    for sep in [
        " feat. ",
        " feat ",
        " ft. ",
        " ft ",
        " featuring ",
        " with ",
        " and ",
        " x ",
        " & ",
        "&",
        ",",
        "•",
        "·",
        "/",
    ] {
        s = s.replace(sep, "|");
    }
    let mut tokens: Vec<String> = Vec::new();
    for part in s.split('|') {
        let cleaned = clean_word_alnum(part);
        if cleaned.is_empty()
            || matches!(
                cleaned.as_str(),
                "youtube music" | "unknown artist" | "various artists"
            )
        {
            continue;
        }
        if !tokens.contains(&cleaned) {
            tokens.push(cleaned);
        }
    }
    tokens
}

fn artist_token_slices_overlap(ta: &[String], tb: &[String]) -> bool {
    if ta.is_empty() || tb.is_empty() {
        return false;
    }
    for x in ta {
        for y in tb {
            if x == y {
                return true;
            }
            // Match e.g. "dj mustard" vs "mustard" (full word boundary containment, >= 4 chars)
            let (shorter, longer) = if x.len() <= y.len() { (x, y) } else { (y, x) };
            if shorter.len() >= 4 && longer.split_whitespace().any(|w| w == shorter) {
                return true;
            }
        }
    }
    false
}

fn artists_overlap(a: &str, b: &str) -> bool {
    let ta = artist_tokens(a);
    let tb = artist_tokens(b);
    artist_token_slices_overlap(&ta, &tb)
}

/// Canonicalize a track title by removing non-musical YouTube noise tags
/// (`(Official Audio)`, `(Official Music Video)`, `(feat. ...)`, inline `ft. ...`, leading `Artist - `),
/// while strictly preserving genuine musical variant tags (`slowed`, `remix`, `live`, `instrumental`, etc.).
pub(super) fn canonical_track_title(raw_title: &str, raw_artist: &str) -> String {
    let mut s = normalize_track_key(raw_title);

    // Strip leading "Artist - Title" prefix when it matches one of the credited artists
    if let Some((prefix, rest)) = s.split_once(" - ") {
        let rest_trimmed = rest.trim();
        if !rest_trimmed.is_empty() && artists_overlap(prefix, raw_artist) {
            s = rest_trimmed.to_string();
        }
    }

    // Walk bracketed `(...)` and `[...]` groups: drop noise tags, keep musical variants
    let mut rebuilt = String::with_capacity(s.len());
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '(' || ch == '[' {
            let close = if ch == '(' { ')' } else { ']' };
            if let Some(rel_end) = chars[i + 1..].iter().position(|&c| c == close) {
                let end = i + 1 + rel_end;
                let inner: String = chars[i + 1..end].iter().collect();
                let inner_trimmed = inner.trim();
                if !is_noise_bracket_tag(inner_trimmed) {
                    rebuilt.push(' ');
                    rebuilt.push_str(inner_trimmed);
                    rebuilt.push(' ');
                }
                i = end + 1;
                continue;
            }
        }
        rebuilt.push(ch);
        i += 1;
    }

    // Strip unbracketed trailing " ft. ..." / " feat. ..." / " featuring ..."
    let mut stripped = rebuilt;
    for marker in [" feat. ", " feat ", " ft. ", " ft ", " featuring "] {
        if let Some(pos) = stripped.find(marker) {
            stripped.truncate(pos);
        }
    }

    clean_word_alnum(&stripped)
}

fn is_distinctive_title(canonical: &str) -> bool {
    canonical.split_whitespace().count() >= 2 || canonical.chars().count() >= 10
}

fn track_metadata_score(t: &TrackItem) -> u8 {
    let mut score = 0u8;
    if t.album
        .as_deref()
        .map(|a| !a.trim().is_empty())
        .unwrap_or(false)
    {
        score += 3;
    }
    if t.duration_secs > 0 {
        score += 2;
    }
    if t.artist_id.is_some() {
        score += 2;
    }
    let lower_title = t.title.to_lowercase();
    let looks_like_video_noise = lower_title.contains("official")
        || lower_title.contains("music video")
        || lower_title.contains("lyric")
        || lower_title.contains(" - ");
    if !looks_like_video_noise {
        score += 2;
    }
    score
}

fn tracks_are_duplicate(a: &TrackItem, b: &TrackItem) -> bool {
    if a.video_id == b.video_id {
        return true;
    }
    let ta = canonical_track_title(&a.title, &a.artist);
    let tb = canonical_track_title(&b.title, &b.artist);
    if ta.is_empty() || ta != tb {
        return false;
    }
    if artists_overlap(&a.artist, &b.artist) {
        return true;
    }
    // Cross-channel fan re-uploads (e.g. "bleood" vs "oranyan"):
    // Only match when the canonical title is distinctive (not a generic 1-word title)
    // and both known durations are within 8 seconds.
    is_distinctive_title(&ta)
        && a.duration_secs > 0
        && b.duration_secs > 0
        && a.duration_secs.abs_diff(b.duration_secs) <= 8
}

/// Deduplicate artist tracks by `video_id` AND canonical title/artist match,
/// always keeping the higher-metadata entry (album-tagged audio track with duration over video dupes).
pub fn dedupe_artist_tracks(tracks: Vec<TrackItem>) -> Vec<TrackItem> {
    let mut out: Vec<TrackItem> = Vec::with_capacity(tracks.len());
    for cand in tracks {
        if let Some(pos) = out
            .iter()
            .position(|existing| tracks_are_duplicate(existing, &cand))
        {
            if track_metadata_score(&cand) > track_metadata_score(&out[pos]) {
                out[pos] = cand;
            }
        } else {
            out.push(cand);
        }
    }
    out
}

/// Deduplicate queue/radio tracks by `video_id`, canonical `(title, artist)` overlap
/// (stripping `(Official Audio)`, `(feat. ...)`, `Artist - Title`, reordered artists),
/// or cross-channel fan re-uploads with identical distinctive titles and matching durations (`<= 8s`).
pub fn is_duplicate_track(existing: &[TrackItem], cand: &TrackItem) -> bool {
    existing.iter().any(|q| tracks_are_duplicate(q, cand))
}

struct IndexedTrackKey {
    artist_tokens: Vec<String>,
    duration_secs: u32,
    distinctive_title: bool,
}

/// Deduplicate radio `candidates` against `existing` and within `candidates`,
/// preserving 100% of `is_duplicate_track` semantics in O(N + M) time.
pub fn dedupe_radio_candidates(
    existing: &[TrackItem],
    candidates: Vec<TrackItem>,
) -> Vec<TrackItem> {
    if candidates.is_empty() {
        return Vec::new();
    }

    let mut seen_ids: HashSet<String> = HashSet::with_capacity(existing.len() + candidates.len());
    let mut by_title: HashMap<String, Vec<IndexedTrackKey>> =
        HashMap::with_capacity(existing.len() + candidates.len());

    for track in existing {
        seen_ids.insert(track.video_id.clone());
        let canon = canonical_track_title(&track.title, &track.artist);
        if !canon.is_empty() {
            let distinctive_title = is_distinctive_title(&canon);
            by_title.entry(canon).or_default().push(IndexedTrackKey {
                artist_tokens: artist_tokens(&track.artist),
                duration_secs: track.duration_secs,
                distinctive_title,
            });
        }
    }

    let mut surviving = Vec::with_capacity(candidates.len());
    for cand in candidates {
        if seen_ids.contains(&cand.video_id) {
            continue;
        }
        let canon = canonical_track_title(&cand.title, &cand.artist);
        let cand_tokens = artist_tokens(&cand.artist);
        let is_dup = if canon.is_empty() {
            false
        } else if let Some(bucket) = by_title.get(&canon) {
            bucket.iter().any(|entry| {
                artist_token_slices_overlap(&entry.artist_tokens, &cand_tokens)
                    || (entry.distinctive_title
                        && entry.duration_secs > 0
                        && cand.duration_secs > 0
                        && entry.duration_secs.abs_diff(cand.duration_secs) <= 8)
            })
        } else {
            false
        };

        if is_dup {
            continue;
        }

        seen_ids.insert(cand.video_id.clone());
        if !canon.is_empty() {
            let distinctive_title = is_distinctive_title(&canon);
            by_title.entry(canon).or_default().push(IndexedTrackKey {
                artist_tokens: cand_tokens,
                duration_secs: cand.duration_secs,
                distinctive_title,
            });
        }
        surviving.push(cand);
    }

    surviving
}

/// Recursively extract `musicResponsiveListItemRenderer` tracks from any `WEB_REMIX` browse / continuation JSON.
pub fn extract_web_remix_tracks(val: &Value, out: &mut Vec<TrackItem>, limit: usize) {
    if out.len() >= limit {
        return;
    }
    let mut seen: HashSet<String> = out.iter().map(|t| t.video_id.clone()).collect();
    extract_web_remix_tracks_inner(val, out, &mut seen, limit);
}

fn extract_web_remix_tracks_inner(
    val: &Value,
    out: &mut Vec<TrackItem>,
    seen: &mut HashSet<String>,
    limit: usize,
) {
    if out.len() >= limit {
        return;
    }
    match val {
        Value::Object(map) => {
            if let Some(row) = map.get("musicResponsiveListItemRenderer")
                && let Some(track) = parse_music_responsive_track(row)
                && seen.insert(track.video_id.clone())
            {
                out.push(track);
                return;
            }
            for child in map.values() {
                if out.len() >= limit {
                    break;
                }
                extract_web_remix_tracks_inner(child, out, seen, limit);
            }
        }
        Value::Array(arr) => {
            for item in arr {
                if out.len() >= limit {
                    break;
                }
                extract_web_remix_tracks_inner(item, out, seen, limit);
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

    if duration_secs == 0
        && let Some(fixed) = row.get("fixedColumns").and_then(|v| v.as_array())
    {
        for col in fixed {
            let txt = extract_text(col.pointer("/musicResponsiveListItemFixedColumnRenderer/text"));
            let parsed = parse_duration_text(&txt);
            if parsed > 0 {
                duration_secs = parsed;
                break;
            }
        }
    }

    let thumb = extract_music_thumbnail(row);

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
    let mut seen: HashSet<String> = out.iter().map(|p| p.id.clone()).collect();
    extract_web_remix_playlists_inner(val, out, &mut seen, limit);
}

fn extract_web_remix_playlists_inner(
    val: &Value,
    out: &mut Vec<ShelfItem>,
    seen: &mut HashSet<String>,
    limit: usize,
) {
    if out.len() >= limit {
        return;
    }
    match val {
        Value::Object(map) => {
            if let Some(card) = map.get("musicTwoRowItemRenderer")
                && let Some(browse_id) = card
                    .pointer("/navigationEndpoint/browseEndpoint/browseId")
                    .and_then(|v| v.as_str())
                && (browse_id.starts_with("VL") || browse_id.starts_with("PL"))
            {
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
                    let thumb = extract_music_thumbnail(card);
                    if !title.is_empty() && seen.insert(clean_id.to_string()) {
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
            for child in map.values() {
                if out.len() >= limit {
                    break;
                }
                extract_web_remix_playlists_inner(child, out, seen, limit);
            }
        }
        Value::Array(arr) => {
            for item in arr {
                if out.len() >= limit {
                    break;
                }
                extract_web_remix_playlists_inner(item, out, seen, limit);
            }
        }
        _ => {}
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

fn playlist_panel_music_video_type(item: &Value) -> &str {
    item.pointer(
        "/navigationEndpoint/watchEndpoint/watchEndpointMusicSupportedConfigs/watchEndpointMusicConfig/musicVideoType",
    )
    .and_then(|v| v.as_str())
    .unwrap_or("")
}

fn is_audio_music_video_type(mvt: &str) -> bool {
    matches!(
        mvt,
        "MUSIC_VIDEO_TYPE_ATV" | "MUSIC_VIDEO_TYPE_OFFICIAL_SOURCE_MUSIC"
    )
}

fn is_unplayable_panel_item(item: &Value) -> bool {
    item.get("unplayableText").is_some()
}

fn extract_album_from_runs(runs: Option<&[Value]>) -> (Option<String>, Option<String>) {
    let Some(runs) = runs else {
        return (None, None);
    };
    for run in runs {
        let Some(browse_id) = run
            .pointer("/navigationEndpoint/browseEndpoint/browseId")
            .and_then(|v| v.as_str())
            .filter(|id| {
                (id.starts_with("MPREb") || id.starts_with("OLAK")) && is_valid_youtube_id(id)
            })
        else {
            continue;
        };
        if let Some(name) = run
            .get("text")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return (Some(name.to_string()), Some(browse_id.to_string()));
        }
    }
    (None, None)
}

fn parse_playlist_panel_video_renderer(item: &Value) -> Option<TrackItem> {
    if is_unplayable_panel_item(item) {
        return None;
    }
    let vid = item
        .get("videoId")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())?;
    let title = extract_text(item.get("title"));
    if title.is_empty() {
        return None;
    }

    let short_byline = item.get("shortBylineText");
    let long_byline = item.get("longBylineText");
    let short_runs = short_byline
        .and_then(|v| v.get("runs"))
        .and_then(|r| r.as_array())
        .map(Vec::as_slice);
    let long_runs = long_byline
        .and_then(|v| v.get("runs"))
        .and_then(|r| r.as_array())
        .map(Vec::as_slice);

    let (album, album_id) = extract_album_from_runs(long_runs);
    let artist_id =
        extract_artist_id_from_runs(short_runs).or_else(|| extract_artist_id_from_runs(long_runs));

    let short_artist = short_byline
        .map(|v| clean_ytm_track_subtitle(&extract_text(Some(v))))
        .unwrap_or_default();
    let artist = if !short_artist.is_empty() {
        short_artist
    } else if album.is_some()
        && let Some(runs) = long_runs
    {
        let mut parts: Vec<&str> = Vec::new();
        for run in runs {
            let browse_id = run
                .pointer("/navigationEndpoint/browseEndpoint/browseId")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if browse_id.starts_with("MPREb") || browse_id.starts_with("OLAK") {
                break;
            }
            let text = run
                .get("text")
                .and_then(|t| t.as_str())
                .unwrap_or("")
                .trim();
            if !text.is_empty()
                && text != "•"
                && text != "·"
                && text != ","
                && text != "&"
                && !(text.len() == 4 && text.chars().all(|c| c.is_ascii_digit()))
            {
                parts.push(text);
            }
        }
        if parts.is_empty() {
            clean_ytm_track_subtitle(&extract_text(long_byline))
        } else {
            parts.join(", ")
        }
    } else {
        clean_ytm_track_subtitle(&extract_text(long_byline))
    };

    let dur_text = extract_text(item.get("lengthText"));
    let thumb = best_json_thumbnail(
        item.pointer("/thumbnail/thumbnails")
            .unwrap_or(&Value::Null),
    );
    Some(TrackItem {
        video_id: vid.to_string(),
        title,
        artist: if artist.is_empty() {
            "YouTube Music".into()
        } else {
            artist
        },
        artist_id,
        album,
        album_id,
        duration_secs: parse_duration_text(&dur_text),
        thumbnail_url: if thumb.is_empty() {
            format!("https://i.ytimg.com/vi/{vid}/hqdefault.jpg")
        } else {
            thumb
        },
    })
}

fn select_wrapper_panel_renderer<'a>(
    wrapper: &'a Value,
    seed_video_id: Option<&str>,
) -> Option<&'a Value> {
    let primary = wrapper.pointer("/primaryRenderer/playlistPanelVideoRenderer");
    let counterparts: Vec<&Value> = wrapper
        .get("counterpart")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|c| c.pointer("/counterpartRenderer/playlistPanelVideoRenderer"))
                .collect()
        })
        .unwrap_or_default();

    if let Some(seed) = seed_video_id {
        let matches_seed = primary
            .into_iter()
            .chain(counterparts.iter().copied())
            .any(|item| item.get("videoId").and_then(|v| v.as_str()) == Some(seed));
        if matches_seed {
            return None;
        }
    }

    if let Some(p) = primary.filter(|item| !is_unplayable_panel_item(item)) {
        if is_audio_music_video_type(playlist_panel_music_video_type(p)) {
            return Some(p);
        }
        if let Some(atv_cp) = counterparts.iter().copied().find(|c| {
            !is_unplayable_panel_item(c)
                && is_audio_music_video_type(playlist_panel_music_video_type(c))
        }) {
            return Some(atv_cp);
        }
        return Some(p);
    }

    counterparts
        .iter()
        .copied()
        .find(|c| {
            !is_unplayable_panel_item(c)
                && is_audio_music_video_type(playlist_panel_music_video_type(c))
        })
        .or_else(|| {
            counterparts
                .into_iter()
                .find(|c| !is_unplayable_panel_item(c))
        })
}

fn push_deduped_radio_track(out: &mut Vec<TrackItem>, cand: TrackItem) {
    if let Some(pos) = out.iter().position(|t| tracks_are_duplicate(t, &cand)) {
        if track_metadata_score(&cand) > track_metadata_score(&out[pos]) {
            out[pos] = cand;
        }
    } else {
        out.push(cand);
    }
}

/// Extract radio tracks from a `music.youtube.com/youtubei/v1/next` response,
/// unwrapping `playlistPanelVideoWrapperRenderer` into at most one track (preferring
/// official `ATV` audio over `OMV` video counterparts) and skipping any entry whose
/// primary or counterpart video matches `seed_video_id`.
pub fn extract_next_radio_tracks_for_seed(
    val: &Value,
    seed_video_id: Option<&str>,
    out: &mut Vec<TrackItem>,
    limit: usize,
) {
    if out.len() >= limit {
        return;
    }
    match val {
        Value::Object(map) => {
            if let Some(wrapper) = map.get("playlistPanelVideoWrapperRenderer") {
                if let Some(selected) = select_wrapper_panel_renderer(wrapper, seed_video_id)
                    && let Some(cand) = parse_playlist_panel_video_renderer(selected)
                {
                    push_deduped_radio_track(out, cand);
                }
                return;
            }
            if let Some(item) = map.get("playlistPanelVideoRenderer") {
                let is_seed = seed_video_id
                    .is_some_and(|seed| item.get("videoId").and_then(|v| v.as_str()) == Some(seed));
                if !is_seed && let Some(cand) = parse_playlist_panel_video_renderer(item) {
                    push_deduped_radio_track(out, cand);
                }
                return;
            }
            for child in map.values() {
                if out.len() >= limit {
                    break;
                }
                extract_next_radio_tracks_for_seed(child, seed_video_id, out, limit);
            }
        }
        Value::Array(arr) => {
            for entry in arr {
                if out.len() >= limit {
                    break;
                }
                extract_next_radio_tracks_for_seed(entry, seed_video_id, out, limit);
            }
        }
        _ => {}
    }
}

/// Extract `playlistPanelVideoRenderer` tracks from a `music.youtube.com/youtubei/v1/next` Radio response.
pub fn extract_next_radio_tracks(val: &Value, out: &mut Vec<TrackItem>, limit: usize) {
    extract_next_radio_tracks_for_seed(val, None, out, limit);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ytm::parse_iso8601_duration;
    use serde_json::json;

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
    fn smart_dedup_catches_official_tags_feats_reordered_artists_and_fan_reuploads() {
        let mk = |id: &str, title: &str, artist: &str, dur: u32| TrackItem {
            video_id: id.into(),
            title: title.into(),
            artist: artist.into(),
            artist_id: None,
            album: None,
            album_id: None,
            duration_secs: dur,
            thumbnail_url: String::new(),
        };

        // 1. Official Audio / Video suffix
        let bday = mk("v1", "Birthday Song", "ApolloRed1, OsamaSon & Pz'", 177);
        let bday_off = mk(
            "v2",
            "Birthday Song (Official Audio)",
            "ApolloRed1, OsamaSon & Pz'",
            177,
        );
        assert!(is_duplicate_track(&[bday], &bday_off));

        // 2. Featured artist in title vs artist column + DJ prefix
        let backrooms_a = mk("v3", "BACKROOMS (feat. Travis Scott)", "Playboi Carti", 161);
        let backrooms_b = mk("v4", "BACKROOMS", "Playboi Carti & Travis Scott", 161);
        assert!(is_duplicate_track(&[backrooms_a], &backrooms_b));

        let lr_a = mk("v5", "Left, Right ft. DJ Mustard", "YG", 402);
        let lr_b = mk("v6", "Left, Right (feat. Mustard)", "YG", 233);
        assert!(is_duplicate_track(&[lr_a], &lr_b));

        // 3. Leading "Artist - Title" video upload vs clean track
        let nc_a = mk("v7", "Don Toliver - No Comments", "Don Toliver", 109);
        let nc_b = mk("v8", "NO COMMENTS", "Don Toliver", 130);
        assert!(is_duplicate_track(&[nc_a], &nc_b));

        // 4. Reordered / subset multi-artist credits
        let lln_a = mk(
            "v9",
            "Living Life, In The Night (Official Video)",
            "Sierra Kidd & Cheriimoya",
            138,
        );
        let lln_b = mk(
            "v10",
            "Living Life, In The Night",
            "Cheriimoya & Sierra Kidd",
            123,
        );
        assert!(is_duplicate_track(&[lln_a], &lln_b));

        let fwu_a = mk("v11", "FWU", "Don Toliver & Mustard", 171);
        let fwu_b = mk("v12", "FWU", "Don Toliver", 119);
        assert!(is_duplicate_track(&[fwu_a], &fwu_b));

        // 5. Cross-channel fan re-upload (different artist, identical distinctive title, <= 8s duration diff)
        let custo_a = mk("v13", "custo a burger", "bleood", 98);
        let custo_b = mk("v14", "custo a burger", "oranyan", 101);
        assert!(is_duplicate_track(&[custo_a], &custo_b));

        let money_a = mk(
            "v15",
            "i aint start making money till i started",
            "bleood",
            108,
        );
        let money_b = mk(
            "v16",
            "i aint start making money till i started",
            "oranyan",
            108,
        );
        assert!(is_duplicate_track(&[money_a], &money_b));

        // Negative cases: MUST NOT deduplicate genuine musical variants or generic 1-word titles across different artists
        let win_orig = mk("v17", "win again", "trucky", 120);
        let win_slowed = mk("v18", "win again (slowed)", "trucky", 150);
        let win_remix = mk("v19", "win again (Remix)", "trucky", 122);
        assert!(!is_duplicate_track(
            std::slice::from_ref(&win_orig),
            &win_slowed
        ));
        assert!(!is_duplicate_track(
            std::slice::from_ref(&win_orig),
            &win_remix
        ));

        let stay_a = mk("v20", "Stay", "The Kid LAROI", 141);
        let stay_b = mk("v21", "Stay", "Rihanna", 145);
        assert!(!is_duplicate_track(&[stay_a], &stay_b));
    }

    #[test]
    fn dedupe_radio_candidates_matches_is_duplicate_track_on_1000_track_queue() {
        let mk = |id: &str, title: &str, artist: &str, dur: u32| TrackItem {
            video_id: id.into(),
            title: title.into(),
            artist: artist.into(),
            artist_id: None,
            album: None,
            album_id: None,
            duration_secs: dur,
            thumbnail_url: String::new(),
        };

        let existing: Vec<TrackItem> = (0..1000)
            .map(|i| {
                mk(
                    &format!("ex_{i:04}"),
                    &format!("Existing Track Number {i}"),
                    if i % 3 == 0 {
                        "Artist Alpha, Artist Beta"
                    } else if i % 3 == 1 {
                        "Artist Gamma & DJ Mustard"
                    } else {
                        "Solo Performer"
                    },
                    150 + (i as u32 % 120),
                )
            })
            .collect();

        let candidates = vec![
            // Exact video_id match with existing
            mk("ex_0042", "Completely Different", "Other", 200),
            // Official Audio + Artist prefix + feat/reordered artist dupes of existing
            mk(
                "cand_dup_1",
                "Existing Track Number 0 (Official Audio)",
                "Artist Beta & Artist Alpha",
                155,
            ),
            mk(
                "cand_dup_2",
                "Artist Gamma - Existing Track Number 1",
                "Artist Gamma ft. Mustard",
                151,
            ),
            // Cross-channel fan re-upload duplicate (distinctive title, <= 8s duration diff)
            mk(
                "cand_fan_reupload",
                "Existing Track Number 500",
                "Random Reuploader",
                (150 + (500 % 120)) + 5,
            ),
            // Genuinely distinct new candidate #1
            mk("cand_keep_1", "Fresh Song One", "New Artist", 190),
            // Intra-candidate duplicate by video_id of Fresh Song One
            mk("cand_keep_1", "Fresh Song One", "New Artist", 190),
            // Intra-candidate duplicate by canonical title + overlapping artist
            mk(
                "cand_keep_1_mv",
                "Fresh Song One (Official Music Video)",
                "New Artist",
                193,
            ),
            // Musical variants must NOT be deduplicated against Fresh Song One
            mk(
                "cand_keep_slowed",
                "Fresh Song One (slowed)",
                "New Artist",
                230,
            ),
            mk(
                "cand_keep_remix",
                "Fresh Song One (Remix)",
                "New Artist",
                195,
            ),
            // Short generic 1-word title across different artists must NOT be deduplicated
            mk("cand_stay_1", "Stay", "Artist One", 180),
            mk("cand_stay_2", "Stay", "Artist Two", 182),
            // Distinctive title outside 8s duration window across different artists must NOT be deduplicated
            mk(
                "cand_diff_dur",
                "Existing Track Number 500",
                "Another Unrelated Artist",
                (150 + (500 % 120)) + 25,
            ),
        ];

        // Reference sequential evaluation using `is_duplicate_track`
        let mut ref_combined = existing.clone();
        let mut expected = Vec::new();
        for cand in candidates.clone() {
            if !is_duplicate_track(&ref_combined, &cand) {
                ref_combined.push(cand.clone());
                expected.push(cand);
            }
        }

        let actual = dedupe_radio_candidates(&existing, candidates);
        let actual_ids: Vec<&str> = actual.iter().map(|t| t.video_id.as_str()).collect();
        let expected_ids: Vec<&str> = expected.iter().map(|t| t.video_id.as_str()).collect();
        assert_eq!(actual_ids, expected_ids);
        assert_eq!(
            actual_ids,
            vec![
                "cand_keep_1",
                "cand_keep_slowed",
                "cand_keep_remix",
                "cand_stay_1",
                "cand_stay_2",
                "cand_diff_dur",
            ]
        );
    }

    #[test]
    fn extractors_deduplicate_duplicate_ids_and_prepopulated_outputs() {
        let tv_json = json!({
            "items": [
                {
                    "videoRenderer": {
                        "videoId": "tv_1",
                        "title": { "simpleText": "Track One" },
                        "shortBylineText": { "simpleText": "Artist" },
                        "lengthText": { "simpleText": "3:00" }
                    }
                },
                {
                    "videoRenderer": {
                        "videoId": "tv_1",
                        "title": { "simpleText": "Track One Duplicate" },
                        "shortBylineText": { "simpleText": "Artist" },
                        "lengthText": { "simpleText": "3:00" }
                    }
                },
                {
                    "videoRenderer": {
                        "videoId": "tv_2",
                        "title": { "simpleText": "Track Two" },
                        "shortBylineText": { "simpleText": "Artist" },
                        "lengthText": { "simpleText": "2:30" }
                    }
                },
                {
                    "playlistRenderer": {
                        "playlistId": "PL_1",
                        "title": { "simpleText": "Playlist One" }
                    }
                },
                {
                    "playlistRenderer": {
                        "playlistId": "PL_1",
                        "title": { "simpleText": "Playlist One Dup" }
                    }
                }
            ]
        });

        let mut tv_tracks = vec![TrackItem {
            video_id: "tv_2".into(),
            title: "Preexisting".into(),
            artist: "Artist".into(),
            artist_id: None,
            album: None,
            album_id: None,
            duration_secs: 150,
            thumbnail_url: String::new(),
        }];
        extract_tv_tracks(&tv_json, &mut tv_tracks, 10);
        assert_eq!(
            tv_tracks
                .iter()
                .map(|t| t.video_id.as_str())
                .collect::<Vec<_>>(),
            vec!["tv_2", "tv_1"]
        );

        let mut tv_playlists = Vec::new();
        extract_tv_playlists(&tv_json, &mut tv_playlists, 10);
        assert_eq!(tv_playlists.len(), 1);
        assert_eq!(tv_playlists[0].id, "PL_1");
    }

    #[test]
    fn extract_next_radio_tracks_handles_wrapper_without_duplicating_counterpart() {
        let radio = json!({
            "contents": {
                "playlistPanelRenderer": {
                    "contents": [{
                        "playlistPanelVideoWrapperRenderer": {
                            "primaryRenderer": {
                                "playlistPanelVideoRenderer": {
                                    "videoId": "DJCB1ZlseJ8",
                                    "title": { "runs": [{ "text": "Show Me How" }] },
                                    "shortBylineText": { "runs": [{ "text": "Men I Trust" }] },
                                    "lengthText": { "runs": [{ "text": "3:36" }] },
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
                                        "lengthText": { "runs": [{ "text": "3:43" }] },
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
                    }]
                }
            }
        });

        let mut tracks = Vec::new();
        extract_next_radio_tracks(&radio, &mut tracks, 28);
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].video_id, "DJCB1ZlseJ8");
        assert_eq!(tracks[0].title, "Show Me How");
        assert_eq!(tracks[0].duration_secs, 216);
    }

    #[test]
    fn extract_next_radio_tracks_prefers_atv_counterpart_when_wrapper_primary_is_omv() {
        let radio = json!({
            "contents": [{
                "playlistPanelVideoWrapperRenderer": {
                    "primaryRenderer": {
                        "playlistPanelVideoRenderer": {
                            "videoId": "OZRYzH0Q0pU",
                            "title": { "runs": [{ "text": "Show Me How (Garage Session)" }] },
                            "shortBylineText": { "runs": [{ "text": "Men I Trust" }] },
                            "lengthText": { "runs": [{ "text": "3:43" }] },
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
                                "videoId": "DJCB1ZlseJ8",
                                "title": { "runs": [{ "text": "Show Me How" }] },
                                "shortBylineText": { "runs": [{ "text": "Men I Trust" }] },
                                "lengthText": { "runs": [{ "text": "3:36" }] },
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
            }]
        });

        let mut tracks = Vec::new();
        extract_next_radio_tracks(&radio, &mut tracks, 28);
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].video_id, "DJCB1ZlseJ8");
        assert_eq!(tracks[0].title, "Show Me How");
    }

    #[test]
    fn extract_next_radio_tracks_for_seed_skips_wrapper_matching_seed_in_primary_or_counterpart() {
        let radio = json!({
            "contents": [
                {
                    "playlistPanelVideoWrapperRenderer": {
                        "primaryRenderer": {
                            "playlistPanelVideoRenderer": {
                                "videoId": "OZRYzH0Q0pU",
                                "title": { "runs": [{ "text": "Show Me How (Garage Session)" }] },
                                "shortBylineText": { "runs": [{ "text": "Men I Trust" }] },
                                "lengthText": { "runs": [{ "text": "3:43" }] },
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
                                    "videoId": "DJCB1ZlseJ8",
                                    "title": { "runs": [{ "text": "Show Me How" }] },
                                    "shortBylineText": { "runs": [{ "text": "Men I Trust" }] },
                                    "lengthText": { "runs": [{ "text": "3:36" }] },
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
                    "playlistPanelVideoRenderer": {
                        "videoId": "HwBFSyIcIFI",
                        "title": { "runs": [{ "text": "Numb" }] },
                        "shortBylineText": { "runs": [{ "text": "Men I Trust" }] },
                        "lengthText": { "runs": [{ "text": "3:40" }] }
                    }
                }
            ]
        });

        let mut from_omv_seed = Vec::new();
        extract_next_radio_tracks_for_seed(&radio, Some("OZRYzH0Q0pU"), &mut from_omv_seed, 28);
        assert_eq!(from_omv_seed.len(), 1);
        assert_eq!(from_omv_seed[0].video_id, "HwBFSyIcIFI");

        let mut from_atv_seed = Vec::new();
        extract_next_radio_tracks_for_seed(&radio, Some("DJCB1ZlseJ8"), &mut from_atv_seed, 28);
        assert_eq!(from_atv_seed.len(), 1);
        assert_eq!(from_atv_seed[0].video_id, "HwBFSyIcIFI");
    }

    #[test]
    fn extract_next_radio_tracks_extracts_long_byline_album_and_artist_id_and_skips_unplayable() {
        let radio = json!({
            "contents": [
                {
                    "playlistPanelVideoRenderer": {
                        "videoId": "blocked_vid1",
                        "title": { "runs": [{ "text": "Unavailable Track" }] },
                        "shortBylineText": { "runs": [{ "text": "Blocked Artist" }] },
                        "unplayableText": { "runs": [{ "text": "Song is unavailable" }] }
                    }
                },
                {
                    "playlistPanelVideoWrapperRenderer": {
                        "primaryRenderer": {
                            "playlistPanelVideoRenderer": {
                                "videoId": "HwBFSyIcIFI",
                                "title": { "runs": [{ "text": "Numb" }] },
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
                                            "text": "Oncle Jazz",
                                            "navigationEndpoint": {
                                                "browseEndpoint": { "browseId": "MPREb_XCh3l68KVmY" }
                                            }
                                        },
                                        { "text": " • " },
                                        { "text": "2019" }
                                    ]
                                },
                                "lengthText": { "runs": [{ "text": "3:40" }] },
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
                                    "videoId": "xAz_DzPUjrM",
                                    "title": { "runs": [{ "text": "Numb (Album V)" }] },
                                    "shortBylineText": { "runs": [{ "text": "Men I Trust" }] },
                                    "lengthText": { "runs": [{ "text": "3:38" }] }
                                }
                            }
                        }]
                    }
                }
            ]
        });

        let mut tracks = Vec::new();
        extract_next_radio_tracks(&radio, &mut tracks, 28);
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].video_id, "HwBFSyIcIFI");
        assert_eq!(tracks[0].artist, "Men I Trust");
        assert_eq!(
            tracks[0].artist_id.as_deref(),
            Some("UCaPOa_Tg0TThuYSVtUEXb8g")
        );
        assert_eq!(tracks[0].album.as_deref(), Some("Oncle Jazz"));
        assert_eq!(tracks[0].album_id.as_deref(), Some("MPREb_XCh3l68KVmY"));
    }
}
