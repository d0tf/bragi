use crate::config::LyricsProviderId;
use crate::models::{
    AmbientVideoInfo, AudioCacheStats, CollectionDetail, DeepLinkTarget, HomeShelf, LibraryData,
    LyricsResult, PrivacyStats, ShelfItem, TrackItem,
};
use crate::state::SharedAppState;
use crate::ytm;
use tauri::State;

// --- YouTube Music Browsing & Search ---

#[tauri::command]
pub async fn get_home_feed(
    state: State<'_, SharedAppState>,
    force: Option<bool>,
) -> Result<Vec<HomeShelf>, String> {
    if !force.unwrap_or(false) {
        if let Some(cached) = state.fetch_cache.lock().get_home() {
            return Ok(cached);
        }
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
    if state.auth.current_login_generation() == login_gen && !shelves.is_empty() {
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
    if !force.unwrap_or(false) {
        if let Some(cached) = state.fetch_cache.lock().get_search(q) {
            return Ok(cached);
        }
    }
    let (tracks_res, colls_res) = tokio::join!(
        ytm::search_tracks(&state.rustypipe, q),
        ytm::search_collections(&state.rustypipe, q)
    );
    let result = (
        tracks_res.unwrap_or_default(),
        colls_res.unwrap_or_default(),
    );
    if !result.0.is_empty() || !result.1.is_empty() {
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
    if !ytm::is_valid_youtube_id(&id) {
        return Err("Invalid collection ID".into());
    }
    if !force.unwrap_or(false) {
        if let Some(cached) = state.fetch_cache.lock().get_collection(&kind, &id) {
            return Ok(cached);
        }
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
    if state.auth.current_login_generation() == login_gen {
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
    if !ytm::is_valid_youtube_id(&video_id) {
        return Err("Invalid video ID".into());
    }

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
    if !force.unwrap_or(false) {
        if let Some(mut cached) = state.fetch_cache.lock().get_library() {
            cached.local_recent = local_recent;
            return Ok(cached);
        }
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
    if state.auth.current_login_generation() == login_gen {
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
    if !ytm::is_valid_youtube_id(&video_id) {
        return Err("Invalid YouTube video ID".into());
    }
    let (lyrics_cfg, dnt_cfg) = {
        let cfg = state.config.lock();
        (cfg.synced_lyrics.clone(), cfg.do_not_track.clone())
    };
    Ok(state
        .lyrics
        .get_lyrics(
            &state.http,
            &state.rustypipe,
            &video_id,
            &title,
            &artist,
            album.as_deref(),
            duration_secs,
            forced_provider,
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

#[tauri::command]
pub fn sanitize_share_url(state: State<'_, SharedAppState>, url: String) -> String {
    let cfg = state.config.lock().do_not_track.clone();
    state.dnt.sanitize_url(&url, &cfg)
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
