use crate::config::LyricsProviderId;
use crate::models::{
    AmbientVideoInfo, AudioCacheStats, CollectionDetail, DeepLinkTarget, HomeShelf, LibraryData,
    LyricsResult, PrivacyStats, ShelfItem, TrackItem,
};
use crate::plugins::lyrics::LyricsQuery;
use crate::state::SharedAppState;
use crate::ytm;
use tauri::State;

// --- YouTube Music Browsing & Search ---

fn should_use_cache(force: Option<bool>) -> bool {
    !force.unwrap_or(false)
}

fn validate_browse_id(id: &str, err_msg: &str) -> Result<(), String> {
    if !ytm::is_valid_youtube_id(id) {
        return Err(err_msg.into());
    }
    Ok(())
}

fn should_cache_for_login_generation(started_gen: u64, current_gen: u64) -> bool {
    current_gen == started_gen
}

fn should_cache_home_shelves(started_gen: u64, current_gen: u64, shelves: &[HomeShelf]) -> bool {
    should_cache_for_login_generation(started_gen, current_gen) && !shelves.is_empty()
}

fn should_cache_search_result(tracks: &[TrackItem], collections: &[ShelfItem]) -> bool {
    !tracks.is_empty() || !collections.is_empty()
}

fn overlay_library_local_recent(
    mut cached: LibraryData,
    local_recent: Vec<TrackItem>,
) -> LibraryData {
    cached.local_recent = local_recent;
    cached
}

#[tauri::command]
pub async fn get_home_feed(
    state: State<'_, SharedAppState>,
    force: Option<bool>,
) -> Result<Vec<HomeShelf>, String> {
    if should_use_cache(force)
        && let Some(cached) = state.fetch_cache.lock().get_home()
    {
        return Ok(cached);
    }
    let login_gen = state.auth.current_login_generation();
    let is_logged_in = state.auth.get_state().await.is_logged_in;
    let ytm_cookie = state.auth.get_ytm_cookie().await;
    let dnt_cfg = state.config.lock().do_not_track.clone();
    let local_recent = state.local_recent.lock().clone();
    let shelves = ytm::fetch_home_shelves(
        &state.http,
        &state.rustypipe,
        is_logged_in,
        ytm_cookie.as_deref(),
        &local_recent,
        &dnt_cfg,
        &state.dnt,
    )
    .await;
    if should_cache_home_shelves(login_gen, state.auth.current_login_generation(), &shelves) {
        state.fetch_cache.lock().put_home(shelves.clone());
    }
    Ok(shelves)
}

#[tauri::command]
pub async fn search_music(
    state: State<'_, SharedAppState>,
    query: String,
    force: Option<bool>,
) -> Result<(Vec<TrackItem>, Vec<ShelfItem>), String> {
    let q = query.trim();
    if q.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    if should_use_cache(force)
        && let Some(cached) = state.fetch_cache.lock().get_search(q)
    {
        return Ok(cached);
    }
    let (tracks_res, colls_res) = tokio::join!(
        ytm::search_tracks(&state.rustypipe, q),
        ytm::search_collections(&state.rustypipe, q)
    );
    let result = (
        tracks_res.unwrap_or_default(),
        colls_res.unwrap_or_default(),
    );
    if should_cache_search_result(&result.0, &result.1) {
        state.fetch_cache.lock().put_search(q, result.clone());
    }
    Ok(result)
}

#[tauri::command]
pub async fn get_collection_detail(
    state: State<'_, SharedAppState>,
    id: String,
    kind: String,
    force: Option<bool>,
) -> Result<CollectionDetail, String> {
    validate_browse_id(&id, "Invalid collection ID")?;
    if should_use_cache(force)
        && let Some(cached) = state.fetch_cache.lock().get_collection(&kind, &id)
    {
        return Ok(cached);
    }
    let login_gen = state.auth.current_login_generation();
    let is_logged_in = state.auth.get_state().await.is_logged_in;
    let ytm_cookie = state.auth.get_ytm_cookie().await;
    let detail = ytm::get_collection(
        &state.http,
        &state.rustypipe,
        is_logged_in,
        ytm_cookie.as_deref(),
        &id,
        &kind,
    )
    .await?;
    if should_cache_for_login_generation(login_gen, state.auth.current_login_generation()) {
        state
            .fetch_cache
            .lock()
            .put_collection(&kind, &id, detail.clone());
    }
    Ok(detail)
}

#[tauri::command]
pub async fn resolve_ambient_video(
    state: State<'_, SharedAppState>,
    video_id: String,
    title: String,
    artist: String,
) -> Result<Option<AmbientVideoInfo>, String> {
    validate_browse_id(&video_id, "Invalid video ID")?;

    if let Some(existing) = state.get_ambient_video(&video_id) {
        return Ok(Some(AmbientVideoInfo {
            key: video_id,
            mime_type: existing.mime_type,
            duration_secs: existing.duration_secs,
            is_music_video: existing.is_music_video,
        }));
    }

    let Some(resolved) = ytm::resolve_ambient_video_stream(
        &state.http,
        &state.rustypipe,
        &video_id,
        &title,
        &artist,
    )
    .await
    else {
        return Ok(None);
    };

    let info = AmbientVideoInfo {
        key: video_id.clone(),
        mime_type: resolved.mime_type.clone(),
        duration_secs: resolved.duration_secs,
        is_music_video: resolved.is_music_video,
    };
    state.put_ambient_video(video_id, resolved);
    Ok(Some(info))
}

#[tauri::command]
pub async fn get_library_data(
    state: State<'_, SharedAppState>,
    force: Option<bool>,
) -> Result<LibraryData, String> {
    let local_recent = state.local_recent.lock().clone();
    if should_use_cache(force)
        && let Some(cached) = state.fetch_cache.lock().get_library()
    {
        return Ok(overlay_library_local_recent(cached, local_recent));
    }
    let login_gen = state.auth.current_login_generation();
    let is_logged_in = state.auth.get_state().await.is_logged_in;
    let ytm_cookie = state.auth.get_ytm_cookie().await;
    let data = ytm::fetch_library(
        &state.http,
        &state.rustypipe,
        is_logged_in,
        ytm_cookie.as_deref(),
        local_recent,
    )
    .await;
    if should_cache_for_login_generation(login_gen, state.auth.current_login_generation()) {
        state.fetch_cache.lock().put_library(data.clone());
    }
    Ok(data)
}

// --- Synced Lyrics (Strictly LRClib + YouTube Music Only) ---

#[tauri::command]
pub async fn get_synced_lyrics(
    state: State<'_, SharedAppState>,
    video_id: String,
    title: String,
    artist: String,
    album: Option<String>,
    duration_secs: u32,
    forced_provider: Option<LyricsProviderId>,
) -> Result<Option<LyricsResult>, String> {
    validate_browse_id(&video_id, "Invalid YouTube video ID")?;
    let (lyrics_cfg, dnt_cfg) = {
        let cfg = state.config.lock();
        (cfg.synced_lyrics.clone(), cfg.do_not_track.clone())
    };
    let query = LyricsQuery {
        video_id: &video_id,
        title: &title,
        artist: &artist,
        album: album.as_deref(),
        duration_secs,
        forced_provider,
    };
    Ok(state
        .lyrics
        .get_lyrics(
            &state.http,
            &state.rustypipe,
            &query,
            &lyrics_cfg,
            &dnt_cfg,
            &state.dnt,
        )
        .await)
}

// --- Do Not Track / Privacy ---

#[tauri::command]
pub fn get_privacy_stats(state: State<'_, SharedAppState>) -> PrivacyStats {
    state.dnt.stats()
}

// --- Offline Audio Cache ---

#[tauri::command]
pub fn get_audio_cache_stats(state: State<'_, SharedAppState>) -> AudioCacheStats {
    state.audio_cache.stats()
}

#[tauri::command]
pub async fn clear_audio_cache(
    state: State<'_, SharedAppState>,
) -> Result<AudioCacheStats, String> {
    state.next_prefetch.lock().clear();
    let cache = state.audio_cache.clone();
    tokio::task::spawn_blocking(move || cache.clear())
        .await
        .map_err(|e| format!("Failed to clear audio cache: {e}"))
}

// --- Deep Links (`bragi://play?v|list|browse|channel=...`) ---

#[tauri::command]
pub fn take_pending_deep_link(state: State<'_, SharedAppState>) -> Option<DeepLinkTarget> {
    state.pending_deep_link.lock().take()
}

#[tauri::command]
pub async fn resolve_track_metadata(
    state: State<'_, SharedAppState>,
    video_id: String,
) -> Result<TrackItem, String> {
    ytm::fetch_track_metadata(&state.rustypipe, &video_id).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::FetchCache;

    fn sample_track(id: &str) -> TrackItem {
        TrackItem {
            video_id: id.into(),
            title: format!("Title {id}"),
            artist: "Artist".into(),
            artist_id: None,
            album: None,
            album_id: None,
            duration_secs: 180,
            thumbnail_url: String::new(),
        }
    }

    #[test]
    fn browse_id_validation_accepts_valid_ids_and_rejects_traversal_and_query_injection() {
        assert!(validate_browse_id("PL12345_abc-XYZ", "Invalid collection ID").is_ok());
        assert!(validate_browse_id("LM", "Invalid collection ID").is_ok());
        assert!(validate_browse_id("dQw4w9WgXcQ", "Invalid video ID").is_ok());

        for bad in [
            "",
            "../etc",
            "abc?foo=bar",
            "abc&mine=true",
            "id with space",
        ] {
            assert_eq!(
                validate_browse_id(bad, "Invalid collection ID").unwrap_err(),
                "Invalid collection ID"
            );
            assert_eq!(
                validate_browse_id(bad, "Invalid video ID").unwrap_err(),
                "Invalid video ID"
            );
        }
    }

    #[test]
    fn cache_bypass_and_generation_invalidation_predicates_behave_correctly() {
        assert!(should_use_cache(None));
        assert!(should_use_cache(Some(false)));
        assert!(!should_use_cache(Some(true)));

        let shelf = HomeShelf {
            title: "Quick Picks".into(),
            subtitle: None,
            items: Vec::new(),
            layout: None,
        };
        assert!(!should_cache_home_shelves(1, 1, &[]));
        assert!(!should_cache_home_shelves(
            1,
            2,
            std::slice::from_ref(&shelf)
        ));
        assert!(should_cache_home_shelves(
            2,
            2,
            std::slice::from_ref(&shelf)
        ));

        assert!(should_cache_for_login_generation(3, 3));
        assert!(!should_cache_for_login_generation(3, 4));

        assert!(!should_cache_search_result(&[], &[]));
        assert!(should_cache_search_result(
            &[sample_track("dQw4w9WgXcQ")],
            &[]
        ));
    }

    #[test]
    fn fetch_cache_bypass_library_invalidation_and_local_recent_overlay() {
        let mut cache = FetchCache::default();
        let home = vec![HomeShelf {
            title: "Home".into(),
            subtitle: None,
            items: Vec::new(),
            layout: None,
        }];
        cache.put_home(home.clone());
        assert!(should_use_cache(None));
        assert_eq!(cache.get_home().map(|s| s.len()), Some(1));
        assert!(!should_use_cache(Some(true)));

        cache.put_library(LibraryData {
            liked_tracks: vec![sample_track("t1")],
            playlists: Vec::new(),
            history: Vec::new(),
            local_recent: vec![sample_track("old_local")],
            sync_notice: None,
        });
        let cached_lib = cache.get_library().expect("cached library present");
        let overlaid = overlay_library_local_recent(cached_lib, vec![sample_track("fresh_local")]);
        assert_eq!(overlaid.liked_tracks.len(), 1);
        assert_eq!(overlaid.local_recent[0].video_id, "fresh_local");

        cache.invalidate_library();
        assert!(cache.get_library().is_none());
        // Invalidating library keeps home/collection caches until explicit clear().
        assert!(cache.get_home().is_some());
        cache.clear();
        assert!(cache.get_home().is_none());
    }
}
