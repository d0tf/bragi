use crate::audio::cache::CacheLookup;
use crate::audio::engine::AudioCommand;
use crate::config::{
    AppConfig, DoNotTrackConfig, EqPreset, EqualizerConfig, LyricsProviderId, QualityChangerConfig,
    QualityPreference, SponsorBlockConfig, builtin_eq_presets,
};
use crate::models::{
    AmbientVideoInfo, AudioCacheStats, AuthState, CollectionDetail, DeviceLoginPrompt, HomeShelf,
    LibraryData, LyricsResult, PlayerStateSnapshot, PrivacyStats, ResolvedAudioStream, ShelfItem,
    TrackItem,
};
use crate::plugins::precise_volume::step_volume;
use crate::plugins::sponsorblock;
use crate::state::SharedAppState;
use crate::ytm;
use std::sync::atomic::{AtomicU64, Ordering};
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use tauri_plugin_opener::OpenerExt;

const YTM_LOGIN_WINDOW_LABEL: &str = "ytm-login";
const YTM_SIGNIN_URL: &str = "https://accounts.google.com/ServiceLogin?service=youtube&continue=https%3A%2F%2Fmusic.youtube.com%2F";

// --- Config & Settings ---

#[tauri::command]
pub fn get_config(state: State<'_, SharedAppState>) -> AppConfig {
    state.config.lock().clone()
}

#[tauri::command]
pub fn get_builtin_eq_presets() -> Vec<EqPreset> {
    builtin_eq_presets()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ConfigUpdateEffects {
    eq_changed: bool,
    volume_curve_changed: bool,
    discord_changed: bool,
    cache_enabled_changed: bool,
    cache_budget_changed: bool,
    autostart_changed: bool,
    global_shortcuts_changed: bool,
}

fn merge_config_update(
    prev: &AppConfig,
    mut incoming: AppConfig,
) -> (AppConfig, ConfigUpdateEffects) {
    // Do Not Track privacy protection is always enabled by default and cannot be disabled.
    incoming.do_not_track = crate::config::DoNotTrackConfig::default();
    // Runtime playback volume is owned exclusively by `set_volume` / `step_precise_volume` /
    // global volume shortcuts; never let a stale frontend `AppConfig` snapshot clobber it.
    incoming.precise_volume.saved_volume = prev.precise_volume.saved_volume;

    let effects = ConfigUpdateEffects {
        eq_changed: prev.equalizer != incoming.equalizer,
        volume_curve_changed: prev.precise_volume.exponential_curve
            != incoming.precise_volume.exponential_curve,
        discord_changed: prev.discord != incoming.discord,
        cache_enabled_changed: prev.audio_cache.enabled != incoming.audio_cache.enabled,
        cache_budget_changed: prev.audio_cache.max_size_mb != incoming.audio_cache.max_size_mb,
        autostart_changed: prev.general.start_at_login != incoming.general.start_at_login,
        global_shortcuts_changed: prev.precise_volume.enabled != incoming.precise_volume.enabled
            || prev.precise_volume.global_volume_up != incoming.precise_volume.global_volume_up
            || prev.precise_volume.global_volume_down != incoming.precise_volume.global_volume_down,
    };

    (incoming, effects)
}

#[tauri::command]
pub fn update_config(
    app: AppHandle,
    state: State<'_, SharedAppState>,
    new_config: AppConfig,
) -> Result<AppConfig, String> {
    ytm::validate_yt_dlp_path(&new_config.quality_changer.yt_dlp_path)?;
    sponsorblock::validate_sponsorblock_url(&new_config.sponsorblock.api_url)?;

    let (merged, effects) = {
        let mut cfg = state.config.lock();
        let (merged, effects) = merge_config_update(&cfg, new_config);
        *cfg = merged.clone();
        (merged, effects)
    };
    state.persist_config();

    // Sync Equalizer DSP live only when EQ settings actually changed
    if effects.eq_changed {
        state
            .audio
            .send(AudioCommand::UpdateEq(merged.equalizer.clone()));
    }

    // Re-apply live volume only when the exponential volume curve setting changed
    if effects.volume_curve_changed {
        let (live_vol, muted) = {
            let ps = state.player_state.lock();
            (ps.volume_percent, ps.is_muted)
        };
        state.apply_volume(live_vol, muted);
    }

    // Sync Discord Rich Presence live only when Discord settings actually changed
    if effects.discord_changed {
        state.discord.update_config(merged.discord.clone());
    }

    // Sync offline audio cache enabled state & budget if changed
    if effects.cache_enabled_changed {
        state.audio_cache.set_enabled(merged.audio_cache.enabled);
    }
    if effects.cache_budget_changed {
        state
            .audio_cache
            .set_max_bytes(merged.audio_cache.max_bytes());
    }

    // Sync Windows Start-at-Login if changed
    if effects.autostart_changed {
        let autostart = app.autolaunch();
        if merged.general.start_at_login {
            let _ = autostart.enable();
        } else {
            let _ = autostart.disable();
        }
    }

    // Re-register global volume hotkeys if changed
    if effects.global_shortcuts_changed {
        sync_global_volume_shortcuts(&app, &state, &merged);
    }

    let _ = app.emit("config:updated", merged.clone());
    Ok(merged)
}

#[tauri::command]
pub fn update_equalizer(
    app: AppHandle,
    state: State<'_, SharedAppState>,
    eq: EqualizerConfig,
) -> EqualizerConfig {
    state.config.lock().equalizer = eq.clone();
    state.audio.send(AudioCommand::UpdateEq(eq.clone()));
    state.inner().schedule_persist_config();
    let _ = app.emit("config:updated", state.config.lock().clone());
    eq
}

pub fn sync_global_volume_shortcuts(app: &AppHandle, state: &SharedAppState, cfg: &AppConfig) {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();

    if !cfg.precise_volume.enabled {
        return;
    }

    let up_key = cfg.precise_volume.global_volume_up.trim().to_string();
    if !up_key.is_empty() {
        let st = state.clone();
        let app_h = app.clone();
        let _ = gs.on_shortcut(up_key.as_str(), move |_app, _shortcut, event| {
            if event.state == ShortcutState::Pressed {
                let (cur, step, muted) = {
                    let ps = st.player_state.lock();
                    let cfg = st.config.lock();
                    (
                        ps.volume_percent,
                        cfg.precise_volume.step_percent,
                        ps.is_muted,
                    )
                };
                let next = step_volume(cur, step, true);
                st.apply_volume(next, muted && next <= 0.0);
                st.schedule_persist_config();
                let _ = app_h.emit("volume:hud", next);
                let _ = app_h.emit("player:state", st.player_state.lock().clone());
            }
        });
    }

    let down_key = cfg.precise_volume.global_volume_down.trim().to_string();
    if !down_key.is_empty() {
        let st = state.clone();
        let app_h = app.clone();
        let _ = gs.on_shortcut(down_key.as_str(), move |_app, _shortcut, event| {
            if event.state == ShortcutState::Pressed {
                let (cur, step, muted) = {
                    let ps = st.player_state.lock();
                    let cfg = st.config.lock();
                    (
                        ps.volume_percent,
                        cfg.precise_volume.step_percent,
                        ps.is_muted,
                    )
                };
                let next = step_volume(cur, step, false);
                st.apply_volume(next, muted && next <= 0.0);
                st.schedule_persist_config();
                let _ = app_h.emit("volume:hud", next);
                let _ = app_h.emit("player:state", st.player_state.lock().clone());
            }
        });
    }
}

// --- YouTube Music Authentication (Ephemeral WebView2 Popup + Paste Cookie Fallback) ---

#[tauri::command]
pub async fn get_auth_state(state: State<'_, SharedAppState>) -> Result<AuthState, String> {
    Ok(state.auth.get_state().await)
}

/// Open an isolated, ephemeral Tauri WebView2 window directly to YouTube Music sign-in.
/// Zero IPC permissions are granted to this window; the instant `music.youtube.com` loads
/// with valid session cookies (`SAPISID`/`__Secure-3PAPISID`), cookies are persisted exclusively
/// in Windows Credential Manager and the popup window is destroyed immediately.
#[tauri::command]
pub async fn start_ytm_webview_login(
    app: AppHandle,
    state: State<'_, SharedAppState>,
) -> Result<(), String> {
    let generation = state.auth.next_login_generation();

    if let Some(existing) = app.get_webview_window(YTM_LOGIN_WINDOW_LABEL) {
        let _ = existing.destroy();
    }

    let login_url = tauri::Url::parse(YTM_SIGNIN_URL)
        .map_err(|e| format!("Invalid YouTube Music login URL: {e}"))?;
    let profile_dir = state.app_data_dir.join("ytm-auth-webview");

    WebviewWindowBuilder::new(
        &app,
        YTM_LOGIN_WINDOW_LABEL,
        WebviewUrl::External(login_url),
    )
    .title("Sign in to YouTube Music — Bragi")
    .inner_size(520.0, 700.0)
    .center()
    .data_directory(profile_dir)
    .on_navigation(|url| {
        let allowed = crate::auth::is_allowed_login_navigation_url(url);
        if !allowed {
            tracing::warn!(
                "Blocked unexpected navigation in ytm-login popup: {}://{:?}",
                url.scheme(),
                url.host_str()
            );
        }
        allowed
    })
    .build()
    .map_err(|e| format!("Failed to open YouTube Music sign-in window: {e}"))?;

    let app_h = app.clone();
    let st = state.inner().clone();
    tauri::async_runtime::spawn(async move {
        let ytm_origin = match tauri::Url::parse("https://music.youtube.com/") {
            Ok(u) => u,
            Err(_) => return,
        };

        loop {
            tokio::time::sleep(std::time::Duration::from_millis(900)).await;
            if !st.auth.is_login_generation_current(generation) {
                return;
            }
            let Some(win) = app_h.get_webview_window(YTM_LOGIN_WINDOW_LABEL) else {
                let _ = app_h.emit("auth:webview-closed", ());
                st.auth.purge_webview_profile_dir().await;
                return;
            };

            let on_ytm = win
                .url()
                .ok()
                .and_then(|u| {
                    u.host_str()
                        .map(|h| h.eq_ignore_ascii_case("music.youtube.com"))
                })
                .unwrap_or(false);
            if !on_ytm {
                continue;
            }

            let Ok(cookies) = win.cookies_for_url(ytm_origin.clone()) else {
                continue;
            };
            let has_sapisid = cookies.iter().any(|c| {
                matches!(c.name(), "SAPISID" | "__Secure-3PAPISID") && !c.value().is_empty()
            });
            let has_sid = cookies.iter().any(|c| {
                matches!(c.name(), "SID" | "__Secure-3PSID" | "__Secure-1PSID")
                    && !c.value().is_empty()
            });
            if !has_sapisid || !has_sid {
                continue;
            }

            let cookie_header = cookies
                .iter()
                .map(|c| format!("{}={}", c.name(), c.value()))
                .collect::<Vec<_>>()
                .join("; ");

            match st
                .auth
                .complete_cookie_login(&st.http, &st.rustypipe, &cookie_header, Some(generation))
                .await
            {
                Ok(auth_state) => {
                    st.fetch_cache.lock().invalidate_library();
                    let _ = win.destroy();
                    let _ = app_h.emit("auth:state-changed", auth_state);
                    st.auth.purge_webview_profile_dir().await;
                    return;
                }
                Err(e) if e.starts_with("Failed to store session") => {
                    tracing::error!("YouTube Music popup sign-in storage failed: {e}");
                    let _ = win.destroy();
                    let _ = app_h.emit("auth:webview-error", e);
                    st.auth.purge_webview_profile_dir().await;
                    return;
                }
                Err(e) => {
                    tracing::debug!("Waiting for full YouTube Music session cookies: {e}");
                }
            }
        }
    });

    Ok(())
}

#[tauri::command]
pub async fn cancel_ytm_login(
    app: AppHandle,
    state: State<'_, SharedAppState>,
) -> Result<(), String> {
    state.auth.cancel_pending_login().await;
    if let Some(win) = app.get_webview_window(YTM_LOGIN_WINDOW_LABEL) {
        let _ = win.destroy();
    }
    let st = state.inner().clone();
    tauri::async_runtime::spawn(async move {
        st.auth.purge_webview_profile_dir().await;
    });
    Ok(())
}

#[tauri::command]
pub async fn login_with_cookie(
    app: AppHandle,
    state: State<'_, SharedAppState>,
    cookie_input: String,
) -> Result<AuthState, String> {
    if cookie_input.len() > crate::auth::MAX_COOKIE_INPUT_BYTES {
        return Err(
            "Cookie input is too large (max 512 KB). Export only music.youtube.com cookies and try again."
                .into(),
        );
    }
    let generation = state.auth.next_login_generation();
    if let Some(win) = app.get_webview_window(YTM_LOGIN_WINDOW_LABEL) {
        let _ = win.destroy();
        let st = state.inner().clone();
        tauri::async_runtime::spawn(async move {
            st.auth.purge_webview_profile_dir().await;
        });
    }
    let auth_state = state
        .auth
        .complete_cookie_login(
            &state.http,
            &state.rustypipe,
            &cookie_input,
            Some(generation),
        )
        .await?;
    state.fetch_cache.lock().invalidate_library();
    let _ = app.emit("auth:state-changed", auth_state.clone());
    Ok(auth_state)
}

#[tauri::command]
pub async fn start_browser_login(
    app: AppHandle,
    state: State<'_, SharedAppState>,
) -> Result<DeviceLoginPrompt, String> {
    let prompt = state
        .auth
        .begin_default_browser_login(&state.rustypipe)
        .await?;

    // Open Google's official account picker / device authorization in Windows Default Browser
    if !crate::auth::is_valid_device_verification_url(&prompt.verification_url) {
        return Err("Refusing to open unexpected verification URL".into());
    }
    let _ = app
        .opener()
        .open_url(&prompt.verification_url, None::<&str>);
    Ok(prompt)
}

#[tauri::command]
pub async fn poll_browser_login(
    app: AppHandle,
    state: State<'_, SharedAppState>,
) -> Result<Option<AuthState>, String> {
    let res = state
        .auth
        .poll_login_once(&state.http, &state.rustypipe)
        .await?;
    if let Some(ref auth_state) = res {
        state.fetch_cache.lock().invalidate_library();
        let _ = app.emit("auth:state-changed", auth_state.clone());
    }
    Ok(res)
}

#[tauri::command]
pub async fn cancel_browser_login(state: State<'_, SharedAppState>) -> Result<(), String> {
    state.auth.cancel_pending_login().await;
    Ok(())
}

#[tauri::command]
pub async fn logout(app: AppHandle, state: State<'_, SharedAppState>) -> Result<AuthState, String> {
    if let Some(win) = app.get_webview_window(YTM_LOGIN_WINDOW_LABEL) {
        let _ = win.destroy();
    }
    state.fetch_cache.lock().clear();
    let cleared = state.auth.logout(&state.rustypipe).await;
    let _ = app.emit("auth:state-changed", cleared.clone());
    Ok(cleared)
}

// --- YouTube Music Browsing & Search ---

#[tauri::command]
pub async fn get_home_feed(state: State<'_, SharedAppState>) -> Result<Vec<HomeShelf>, String> {
    let is_logged_in = state.auth.get_state().await.is_logged_in;
    let ytm_cookie = state.auth.get_ytm_cookie().await;
    let dnt_cfg = state.config.lock().do_not_track.clone();
    let local_recent = state.local_recent.lock().clone();
    Ok(ytm::fetch_home_shelves(
        &state.http,
        &state.rustypipe,
        is_logged_in,
        ytm_cookie.as_deref(),
        &local_recent,
        &dnt_cfg,
        &state.dnt,
    )
    .await)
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
    state
        .fetch_cache
        .lock()
        .put_collection(&kind, &id, detail.clone());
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
    state.fetch_cache.lock().put_library(data.clone());
    Ok(data)
}

// --- Playback, Queue, Quality Changer, Precise Volume & SponsorBlock ---

fn apply_play_track_state(
    ps: &mut PlayerStateSnapshot,
    track: &TrackItem,
    queue: Option<Vec<TrackItem>>,
    queue_index: Option<usize>,
) {
    ps.current_track = Some(track.clone());
    ps.is_buffering = true;
    ps.is_playing = true;
    ps.position_secs = 0.0;
    ps.duration_secs = track.duration_secs as f64;
    ps.error_message = None;
    ps.sponsor_segments.clear();
    if let Some(q) = queue {
        if q.is_empty() {
            ps.queue = vec![track.clone()];
            ps.queue_index = 0;
        } else {
            let max_idx = q.len() - 1;
            ps.queue = q;
            ps.queue_index = queue_index.unwrap_or(0).min(max_idx);
        }
    } else if ps.queue.is_empty() {
        ps.queue = vec![track.clone()];
        ps.queue_index = 0;
    } else if let Some(idx) = queue_index {
        ps.queue_index = idx.min(ps.queue.len() - 1);
    }
}

pub(crate) struct TogglePlayPauseTransition {
    pub next_playing: bool,
    pub cancelled_buffering: bool,
    pub track: TrackItem,
    pub position_secs: f64,
    pub duration_secs: f64,
}

pub(crate) fn apply_toggle_play_pause_state(
    ps: &mut PlayerStateSnapshot,
    needs_cold_load: bool,
) -> Option<TogglePlayPauseTransition> {
    let track = ps.current_track.clone()?;
    let was_buffering = ps.is_buffering;
    ps.is_playing = !ps.is_playing;
    let mut cancelled_buffering = false;
    if ps.is_playing && needs_cold_load {
        ps.is_buffering = true;
        ps.error_message = None;
    } else if !ps.is_playing && was_buffering {
        ps.is_buffering = false;
        cancelled_buffering = true;
    }
    Some(TogglePlayPauseTransition {
        next_playing: ps.is_playing,
        cancelled_buffering,
        track,
        position_secs: ps.position_secs,
        duration_secs: ps.duration_secs,
    })
}

/// Pause playback cleanly; returns `true` when an in-flight buffering load was cancelled.
pub(crate) fn apply_pause_state(ps: &mut PlayerStateSnapshot) -> bool {
    let cancelled_buffering = ps.is_buffering;
    ps.is_playing = false;
    ps.is_buffering = false;
    cancelled_buffering
}

/// Reset playback state after an explicit Stop command (`AudioCommand::Stop`).
pub(crate) fn apply_stop_state(ps: &mut PlayerStateSnapshot) {
    ps.is_playing = false;
    ps.is_buffering = false;
    ps.position_secs = 0.0;
}

fn apply_seek_state(
    ps: &mut PlayerStateSnapshot,
    seconds: f64,
) -> (f64, bool, Option<TrackItem>, f64) {
    let clamped = if seconds.is_finite() {
        seconds.max(0.0)
    } else {
        0.0
    };
    ps.position_secs = clamped;
    (
        clamped,
        ps.is_playing,
        ps.current_track.clone(),
        ps.duration_secs,
    )
}

fn apply_repeat_shuffle_state(
    ps: &mut PlayerStateSnapshot,
    repeat_mode: Option<String>,
    shuffle: Option<bool>,
) {
    if let Some(r) = repeat_mode {
        let normalized = r.trim().to_ascii_lowercase();
        if matches!(normalized.as_str(), "off" | "all" | "one") {
            ps.repeat_mode = normalized;
        }
    }
    if let Some(s) = shuffle {
        ps.shuffle = s;
    }
}

fn sanitize_undo_sponsor_skip(uuid: String, from_secs: f64) -> Option<(String, f64)> {
    let trimmed = uuid.trim();
    if trimmed.is_empty() || trimmed.len() > 128 || !from_secs.is_finite() || from_secs < 0.0 {
        return None;
    }
    Some((trimmed.to_string(), from_secs))
}

fn apply_enqueue_track(ps: &mut PlayerStateSnapshot, track: TrackItem, play_next: bool) {
    if ps.queue.is_empty() {
        ps.queue.push(track);
        ps.queue_index = 0;
    } else if play_next {
        let insert_idx = (ps.queue_index + 1).min(ps.queue.len());
        ps.queue.insert(insert_idx, track);
    } else {
        ps.queue.push(track);
    }
}

fn apply_remove_from_queue(ps: &mut PlayerStateSnapshot, index: usize) -> bool {
    if index >= ps.queue.len() || index == ps.queue_index {
        return false;
    }
    ps.queue.remove(index);
    if index < ps.queue_index {
        ps.queue_index -= 1;
    }
    true
}

fn apply_reorder_queue(ps: &mut PlayerStateSnapshot, from_index: usize, to_index: usize) -> bool {
    if from_index >= ps.queue.len() || to_index >= ps.queue.len() || from_index == to_index {
        return false;
    }
    let item = ps.queue.remove(from_index);
    ps.queue.insert(to_index, item);
    if ps.queue_index == from_index {
        ps.queue_index = to_index;
    } else if from_index < ps.queue_index && ps.queue_index <= to_index {
        ps.queue_index -= 1;
    } else if to_index <= ps.queue_index && ps.queue_index < from_index {
        ps.queue_index += 1;
    }
    true
}

fn apply_clear_upcoming_queue(ps: &mut PlayerStateSnapshot) -> bool {
    if ps.queue.is_empty() {
        return false;
    }
    let keep_len = (ps.queue_index + 1).min(ps.queue.len());
    if ps.queue.len() <= keep_len {
        return false;
    }
    ps.queue.truncate(keep_len);
    true
}

fn spawn_background_cache_download(
    state: &SharedAppState,
    video_id: String,
    stream: ResolvedAudioStream,
    quality_cfg: QualityChangerConfig,
) {
    if stream.url.is_empty() {
        return;
    }
    let Some(guard) = state.audio_cache.try_begin_download(&video_id) else {
        return;
    };
    let cache = state.audio_cache.clone();
    tauri::async_runtime::spawn(async move {
        let _guard = guard;
        cache
            .download_and_store(
                video_id,
                stream,
                quality_cfg.preference,
                quality_cfg.codec_preference,
            )
            .await;
    });
}

fn spawn_opportunistic_sponsorblock(
    app: AppHandle,
    state: SharedAppState,
    video_id: String,
    generation: u64,
    sb_cfg: SponsorBlockConfig,
    dnt_cfg: DoNotTrackConfig,
) {
    if !sb_cfg.enabled || sb_cfg.categories.is_empty() {
        return;
    }
    tauri::async_runtime::spawn(async move {
        let segments =
            sponsorblock::fetch_segments(&state.http, &video_id, &sb_cfg, &dnt_cfg, &state.dnt)
                .await;
        if segments.is_empty() || !state.is_playback_generation_current(generation) {
            return;
        }
        let snap = {
            let mut ps = state.player_state.lock();
            if !state.is_playback_generation_current(generation) {
                return;
            }
            ps.sponsor_segments = segments.clone();
            ps.clone()
        };
        state.audio.send(AudioCommand::SetSponsorSegments(segments));
        let _ = app.emit("player:state", snap);
    });
}

#[tauri::command]
pub fn get_player_state(state: State<'_, SharedAppState>) -> PlayerStateSnapshot {
    state.player_state.lock().clone()
}

async fn resolve_and_load_prepared_track(
    app: AppHandle,
    state: SharedAppState,
    track: TrackItem,
    generation: u64,
) -> Result<PlayerStateSnapshot, String> {
    if !ytm::is_valid_youtube_id(&track.video_id) {
        let snap = {
            let mut ps = state.player_state.lock();
            if state.is_playback_generation_current(generation) {
                ps.is_buffering = false;
                ps.is_playing = false;
                ps.error_message = Some("Invalid YouTube video ID".into());
            }
            ps.clone()
        };
        let _ = app.emit("player:state", snap);
        return Err("Invalid YouTube video ID".into());
    }

    let (quality_cfg, sb_cfg, dnt_cfg, cache_enabled) = {
        let cfg = state.config.lock();
        (
            cfg.quality_changer.clone(),
            cfg.sponsorblock.clone(),
            cfg.do_not_track.clone(),
            cfg.audio_cache.enabled,
        )
    };

    let cache_lookup = if cache_enabled {
        state
            .audio_cache
            .get_for_quality(&track.video_id, &quality_cfg)
    } else {
        CacheLookup::Miss
    };

    let (stream_res, local_path, segments) = match cache_lookup {
        CacheLookup::ExactHit(cached_path, cached_stream) => {
            let available = vec![cached_stream.info.clone()];
            (
                Ok((cached_stream, available)),
                Some(cached_path),
                Vec::new(),
            )
        }
        CacheLookup::StaleQualityHit(fallback_path, fallback_stream) => {
            let is_logged_in = state.auth.get_state().await.is_logged_in;
            // Attempt live resolution for updated quality/codec; fall back to cached copy if offline.
            let (res, segs) = tokio::join!(
                ytm::resolve_audio_streams(
                    &state.http,
                    &state.rustypipe,
                    &track.video_id,
                    &quality_cfg,
                    is_logged_in
                ),
                sponsorblock::fetch_segments(
                    &state.http,
                    &track.video_id,
                    &sb_cfg,
                    &dnt_cfg,
                    &state.dnt
                )
            );
            match res {
                Ok(ok) => (Ok(ok), None, segs),
                Err(err) => {
                    tracing::debug!(
                        "Live stream resolution failed for {} ({err}); falling back to cached audio",
                        track.video_id
                    );
                    let available = vec![fallback_stream.info.clone()];
                    (Ok((fallback_stream, available)), Some(fallback_path), segs)
                }
            }
        }
        CacheLookup::Miss => {
            let is_logged_in = state.auth.get_state().await.is_logged_in;
            // Resolve adaptive audio streams + SponsorBlock segments in parallel
            let (res, segs) = tokio::join!(
                ytm::resolve_audio_streams(
                    &state.http,
                    &state.rustypipe,
                    &track.video_id,
                    &quality_cfg,
                    is_logged_in
                ),
                sponsorblock::fetch_segments(
                    &state.http,
                    &track.video_id,
                    &sb_cfg,
                    &dnt_cfg,
                    &state.dnt
                )
            );
            (res, None, segs)
        }
    };

    if !state.is_playback_generation_current(generation) {
        return Ok(state.player_state.lock().clone());
    }

    // Record blocked YouTube web telemetry pings for transparency (native client sends 0 telemetry!)
    if dnt_cfg.enabled {
        state.dnt.record_telemetry_blocked(3);
    }

    match stream_res {
        Ok((chosen, available)) => {
            let resolved_dur = if chosen.duration_secs > 1.0 {
                chosen.duration_secs
            } else {
                track.duration_secs as f64
            };
            let mut enriched_track = track.clone();
            if enriched_track.duration_secs == 0 && resolved_dur > 1.0 {
                enriched_track.duration_secs = resolved_dur.round() as u32;
            }

            {
                let mut ps = state.player_state.lock();
                if !state.is_playback_generation_current(generation) {
                    return Ok(ps.clone());
                }
                ps.active_stream = Some(chosen.info.clone());
                ps.available_streams = available;
                ps.sponsor_segments = segments.clone();
                if resolved_dur > 1.0 {
                    ps.duration_secs = resolved_dur;
                    if let Some(ref mut ct) = ps.current_track {
                        if ct.duration_secs == 0 {
                            ct.duration_secs = resolved_dur.round() as u32;
                        }
                    }
                    let q_idx = ps.queue_index;
                    if let Some(q_item) = ps.queue.get_mut(q_idx) {
                        if q_item.video_id == enriched_track.video_id && q_item.duration_secs == 0 {
                            q_item.duration_secs = resolved_dur.round() as u32;
                        }
                    }
                }
            }

            if !state.is_playback_generation_current(generation) {
                return Ok(state.player_state.lock().clone());
            }

            if enriched_track.duration_secs > 0 && track.duration_secs == 0 {
                state.update_smtc_metadata(&enriched_track);
            }

            // Cache resolved streams for seamless mid-track quality switching
            let full_list = vec![chosen.clone()];
            *state.current_streams.lock() = full_list;

            let is_cache_hit = local_path.is_some();
            let had_segments = !segments.is_empty();
            state.audio.send(AudioCommand::SetSponsorSegments(segments));
            state.audio.send(AudioCommand::Load {
                generation,
                stream: chosen.clone(),
                local_path,
                start_secs: 0.0,
                auto_play: true,
            });

            if is_cache_hit {
                if !had_segments {
                    spawn_opportunistic_sponsorblock(
                        app.clone(),
                        state.clone(),
                        track.video_id.clone(),
                        generation,
                        sb_cfg,
                        dnt_cfg,
                    );
                }
            } else if cache_enabled {
                spawn_background_cache_download(
                    &state,
                    track.video_id.clone(),
                    chosen,
                    quality_cfg,
                );
            }

            // Promote Bragi as the active Windows SMTC media session so hardware media keys route here
            state.update_smtc_metadata(&enriched_track);
            state.update_smtc_playback(true, 0.0);

            state
                .discord
                .update_track(enriched_track.clone(), true, 0.0, resolved_dur);

            // Infinite YouTube Music Auto-Discover Radio:
            // Whenever 4 or fewer tracks remain in Up Next (and auto-discover is enabled), append related tracks.
            let auto_discover = state.config.lock().general.auto_discover_radio;
            let radio_seed = if auto_discover {
                let ps = state.player_state.lock();
                let remaining = ps.queue.len().saturating_sub(ps.queue_index + 1);
                if remaining <= 4 {
                    ps.queue
                        .last()
                        .map(|t| t.video_id.clone())
                        .or_else(|| Some(track.video_id.clone()))
                } else {
                    None
                }
            } else {
                None
            };
            if let Some(seed_vid) = radio_seed {
                let st = state.clone();
                let app_h = app.clone();
                tokio::spawn(async move {
                    let Ok(_radio_guard) = st.radio_expand_lock.try_lock() else {
                        return;
                    };
                    if !st.is_playback_generation_current(generation) {
                        return;
                    }
                    let ytm_cookie = st.auth.get_ytm_cookie().await;
                    let related = ytm::fetch_radio_up_next(
                        &st.http,
                        &st.rustypipe,
                        ytm_cookie.as_deref(),
                        &seed_vid,
                    )
                    .await;
                    if !related.is_empty() && st.is_playback_generation_current(generation) {
                        let snap = {
                            let mut ps = st.player_state.lock();
                            if !st.is_playback_generation_current(generation) {
                                return;
                            }
                            let mut added = 0usize;
                            for cand in related {
                                if !ytm::is_duplicate_track(&ps.queue, &cand) {
                                    ps.queue.push(cand);
                                    added += 1;
                                }
                            }
                            if added == 0 {
                                return;
                            }
                            ps.clone()
                        };
                        let _ = app_h.emit("player:state", snap);
                    }
                });
            }

            let snap = state.player_state.lock().clone();
            state.persist_session();
            let _ = app.emit("player:state", snap.clone());
            Ok(snap)
        }
        Err(err) => {
            let mut ps = state.player_state.lock();
            if !state.is_playback_generation_current(generation) {
                return Ok(ps.clone());
            }
            ps.is_buffering = false;
            ps.is_playing = false;
            ps.error_message = Some(err.clone());
            let snap = ps.clone();
            drop(ps);
            let _ = app.emit("player:state", snap);
            Err(err)
        }
    }
}

pub(crate) async fn play_track_internal(
    app: AppHandle,
    state: SharedAppState,
    track: TrackItem,
    queue: Option<Vec<TrackItem>>,
    queue_index: Option<usize>,
) -> Result<PlayerStateSnapshot, String> {
    if !ytm::is_valid_youtube_id(&track.video_id) {
        return Err("Invalid YouTube video ID".into());
    }

    // Atomically advance generation and update queue/track state inside ONE critical section
    let (generation, snap) = {
        let mut ps = state.player_state.lock();
        let generation = state.next_playback_generation();
        apply_play_track_state(&mut ps, &track, queue, queue_index);
        (generation, ps.clone())
    };
    state.current_streams.lock().clear();
    state.audio.send(AudioCommand::Stop);
    state.push_recent(track.clone());
    state.update_smtc_metadata(&track);
    let _ = app.emit("player:state", snap);

    resolve_and_load_prepared_track(app, state, track, generation).await
}

#[tauri::command]
pub async fn play_track(
    app: AppHandle,
    state: State<'_, SharedAppState>,
    track: TrackItem,
    queue: Option<Vec<TrackItem>>,
    queue_index: Option<usize>,
) -> Result<PlayerStateSnapshot, String> {
    play_track_internal(app, state.inner().clone(), track, queue, queue_index).await
}

pub(crate) async fn load_more_radio_internal(
    app: AppHandle,
    state: SharedAppState,
) -> Result<PlayerStateSnapshot, String> {
    let _radio_guard = state.radio_expand_lock.lock().await;
    let (generation, seed_vid) = {
        let ps = state.player_state.lock();
        let seed = ps
            .queue
            .last()
            .or(ps.current_track.as_ref())
            .map(|t| t.video_id.clone());
        (state.current_playback_generation(), seed)
    };
    let Some(seed) = seed_vid else {
        return Ok(state.player_state.lock().clone());
    };

    let ytm_cookie = state.auth.get_ytm_cookie().await;
    let related =
        ytm::fetch_radio_up_next(&state.http, &state.rustypipe, ytm_cookie.as_deref(), &seed).await;

    let snap = {
        let mut ps = state.player_state.lock();
        if !state.is_playback_generation_current(generation) {
            return Ok(ps.clone());
        }
        for cand in related {
            if !ytm::is_duplicate_track(&ps.queue, &cand) {
                ps.queue.push(cand);
            }
        }
        ps.clone()
    };
    let _ = app.emit("player:state", snap.clone());
    Ok(snap)
}

/// Manually or automatically discover & append fresh YouTube Music Radio tracks to Up Next.
#[tauri::command]
pub async fn load_more_radio(
    app: AppHandle,
    state: State<'_, SharedAppState>,
) -> Result<PlayerStateSnapshot, String> {
    load_more_radio_internal(app, state.inner().clone()).await
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NextQueueAction {
    PlayIndex(usize),
    ExpandRadio,
    Stop,
}

static SHUFFLE_SEED_COUNTER: AtomicU64 = AtomicU64::new(1);

fn next_shuffle_seed() -> u64 {
    let seq = SHUFFLE_SEED_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9E37_79B9_7F4A_7C15);
    let mut z = nanos.wrapping_add(seq.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

pub(crate) fn select_next_queue_index(
    queue_len: usize,
    queue_index: usize,
    shuffle: bool,
    repeat_mode: &str,
    auto_discover_radio: bool,
    rng_seed: u64,
) -> NextQueueAction {
    if queue_len == 0 {
        return NextQueueAction::Stop;
    }
    if shuffle && queue_len > 1 {
        let cur = queue_index.min(queue_len - 1);
        let mut candidate = (rng_seed as usize) % queue_len;
        if candidate == cur {
            candidate = (candidate + 1) % queue_len;
        }
        return NextQueueAction::PlayIndex(candidate);
    }
    let next_idx = queue_index.saturating_add(1);
    if next_idx < queue_len {
        return NextQueueAction::PlayIndex(next_idx);
    }
    if repeat_mode == "all" {
        return NextQueueAction::PlayIndex(0);
    }
    if auto_discover_radio {
        return NextQueueAction::ExpandRadio;
    }
    NextQueueAction::Stop
}

pub(crate) fn select_prev_queue_index(
    queue_len: usize,
    queue_index: usize,
    repeat_mode: &str,
) -> Option<usize> {
    if queue_len == 0 {
        return None;
    }
    let cur = queue_index.min(queue_len - 1);
    if cur > 0 {
        Some(cur - 1)
    } else if repeat_mode == "all" {
        Some(queue_len - 1)
    } else {
        Some(0)
    }
}

pub(crate) fn should_rewind_instead_of_previous(is_buffering: bool, position_secs: f64) -> bool {
    !is_buffering && position_secs > 3.5
}

enum PreparedNextAction {
    RepeatOneWarm {
        track: TrackItem,
        snap: PlayerStateSnapshot,
        duration_secs: f64,
    },
    PlayPrepared {
        track: TrackItem,
        generation: u64,
        snap: PlayerStateSnapshot,
    },
    ExpandRadio {
        generation: u64,
        snap: PlayerStateSnapshot,
    },
    Stop(PlayerStateSnapshot),
}

fn prepare_advance_next_state(
    ps: &mut PlayerStateSnapshot,
    playback_generation: &crate::state::PlaybackGeneration,
    from_ended: bool,
    has_loaded_stream: bool,
    auto_discover: bool,
    rng_seed: u64,
) -> PreparedNextAction {
    if from_ended && ps.repeat_mode == "one" {
        if let Some(track) = ps.current_track.clone() {
            if has_loaded_stream {
                ps.is_playing = true;
                ps.is_buffering = false;
                ps.position_secs = 0.0;
                return PreparedNextAction::RepeatOneWarm {
                    track,
                    snap: ps.clone(),
                    duration_secs: ps.duration_secs,
                };
            }
            let generation = playback_generation.next();
            let idx = ps.queue_index;
            apply_play_track_state(ps, &track, None, Some(idx));
            return PreparedNextAction::PlayPrepared {
                track,
                generation,
                snap: ps.clone(),
            };
        }
    }

    match select_next_queue_index(
        ps.queue.len(),
        ps.queue_index,
        ps.shuffle,
        &ps.repeat_mode,
        auto_discover,
        rng_seed,
    ) {
        NextQueueAction::PlayIndex(target_idx) => {
            if let Some(target) = ps.queue.get(target_idx).cloned() {
                let generation = playback_generation.next();
                apply_play_track_state(ps, &target, None, Some(target_idx));
                PreparedNextAction::PlayPrepared {
                    track: target,
                    generation,
                    snap: ps.clone(),
                }
            } else {
                PreparedNextAction::Stop(ps.clone())
            }
        }
        NextQueueAction::ExpandRadio => {
            let generation = playback_generation.next();
            ps.is_buffering = true;
            ps.is_playing = true;
            ps.position_secs = 0.0;
            ps.error_message = None;
            PreparedNextAction::ExpandRadio {
                generation,
                snap: ps.clone(),
            }
        }
        NextQueueAction::Stop => PreparedNextAction::Stop(ps.clone()),
    }
}

enum PreparedPreviousAction {
    RewindToStart {
        clamped: f64,
        playing: bool,
        track_opt: Option<TrackItem>,
        duration_secs: f64,
        snap: PlayerStateSnapshot,
    },
    PlayPrepared {
        track: TrackItem,
        generation: u64,
        snap: PlayerStateSnapshot,
    },
    Noop(PlayerStateSnapshot),
}

fn prepare_advance_previous_state(
    ps: &mut PlayerStateSnapshot,
    playback_generation: &crate::state::PlaybackGeneration,
) -> PreparedPreviousAction {
    if should_rewind_instead_of_previous(ps.is_buffering, ps.position_secs) {
        let (clamped, playing, track_opt, duration_secs) = apply_seek_state(ps, 0.0);
        return PreparedPreviousAction::RewindToStart {
            clamped,
            playing,
            track_opt,
            duration_secs,
            snap: ps.clone(),
        };
    }

    let Some(prev_idx) = select_prev_queue_index(ps.queue.len(), ps.queue_index, &ps.repeat_mode)
    else {
        return PreparedPreviousAction::Noop(ps.clone());
    };
    let Some(target) = ps.queue.get(prev_idx).cloned() else {
        return PreparedPreviousAction::Noop(ps.clone());
    };
    let generation = playback_generation.next();
    apply_play_track_state(ps, &target, None, Some(prev_idx));
    PreparedPreviousAction::PlayPrepared {
        track: target,
        generation,
        snap: ps.clone(),
    }
}

const MANUAL_SKIP_SETTLE_DELAY: std::time::Duration = std::time::Duration::from_millis(140);

/// Pure-Rust next-track advancement shared by UI commands, AudioEvent::TrackEnded, SMTC, and System Tray.
pub async fn advance_playback_next(
    app: AppHandle,
    state: SharedAppState,
    from_ended: bool,
) -> Result<PlayerStateSnapshot, String> {
    let has_loaded_stream = !state.current_streams.lock().is_empty();
    let auto_discover = state.config.lock().general.auto_discover_radio;
    let rng_seed = next_shuffle_seed();

    let prepared = {
        let mut ps = state.player_state.lock();
        prepare_advance_next_state(
            &mut ps,
            &state.playback_generation,
            from_ended,
            has_loaded_stream,
            auto_discover,
            rng_seed,
        )
    };

    match prepared {
        PreparedNextAction::RepeatOneWarm {
            track,
            snap,
            duration_secs,
        } => {
            state.audio.send(AudioCommand::Seek(0.0));
            state.audio.send(AudioCommand::Play);
            state.update_smtc_playback(true, 0.0);
            state.discord.update_track(track, true, 0.0, duration_secs);
            let _ = app.emit("player:state", snap.clone());
            Ok(snap)
        }
        PreparedNextAction::PlayPrepared {
            track,
            generation,
            snap,
        } => {
            state.current_streams.lock().clear();
            state.audio.send(AudioCommand::Stop);
            state.update_smtc_metadata(&track);
            let _ = app.emit("player:state", snap);
            if !from_ended {
                tokio::time::sleep(MANUAL_SKIP_SETTLE_DELAY).await;
                if !state.is_playback_generation_current(generation) {
                    return Ok(state.player_state.lock().clone());
                }
            }
            state.push_recent(track.clone());
            resolve_and_load_prepared_track(app, state, track, generation).await
        }
        PreparedNextAction::ExpandRadio { generation, snap } => {
            state.current_streams.lock().clear();
            state.audio.send(AudioCommand::Stop);
            let _ = app.emit("player:state", snap);

            let radio_guard = state.radio_expand_lock.lock().await;
            if !state.is_playback_generation_current(generation) {
                return Ok(state.player_state.lock().clone());
            }

            let seed_if_needed = {
                let ps = state.player_state.lock();
                if !state.is_playback_generation_current(generation) {
                    return Ok(ps.clone());
                }
                let next_idx = ps.queue_index.saturating_add(1);
                if next_idx < ps.queue.len() {
                    None
                } else {
                    ps.queue
                        .last()
                        .or(ps.current_track.as_ref())
                        .map(|t| t.video_id.clone())
                }
            };

            if let Some(seed) = seed_if_needed {
                let ytm_cookie = state.auth.get_ytm_cookie().await;
                let related = ytm::fetch_radio_up_next(
                    &state.http,
                    &state.rustypipe,
                    ytm_cookie.as_deref(),
                    &seed,
                )
                .await;
                if !state.is_playback_generation_current(generation) {
                    return Ok(state.player_state.lock().clone());
                }
                if !related.is_empty() {
                    let mut ps = state.player_state.lock();
                    if !state.is_playback_generation_current(generation) {
                        return Ok(ps.clone());
                    }
                    for cand in related {
                        if !ytm::is_duplicate_track(&ps.queue, &cand) {
                            ps.queue.push(cand);
                        }
                    }
                }
            }

            let next_target = {
                let mut ps = state.player_state.lock();
                if !state.is_playback_generation_current(generation) {
                    return Ok(ps.clone());
                }
                let next_idx = ps.queue_index.saturating_add(1);
                if let Some(target) = ps.queue.get(next_idx).cloned() {
                    apply_play_track_state(&mut ps, &target, None, Some(next_idx));
                    Some((target, ps.clone()))
                } else {
                    ps.is_buffering = false;
                    ps.is_playing = false;
                    let snap = ps.clone();
                    drop(ps);
                    drop(radio_guard);
                    let _ = app.emit("player:state", snap.clone());
                    return Ok(snap);
                }
            };
            drop(radio_guard);

            if let Some((target, next_snap)) = next_target {
                state.push_recent(target.clone());
                state.update_smtc_metadata(&target);
                let _ = app.emit("player:state", next_snap);
                resolve_and_load_prepared_track(app, state, target, generation).await
            } else {
                Ok(state.player_state.lock().clone())
            }
        }
        PreparedNextAction::Stop(snap) => Ok(snap),
    }
}

/// Pure-Rust previous-track advancement (rewinds to 0 if not buffering and > 3.5s, otherwise steps back in queue).
pub async fn advance_playback_previous(
    app: AppHandle,
    state: SharedAppState,
) -> Result<PlayerStateSnapshot, String> {
    let has_loaded_stream = !state.current_streams.lock().is_empty();
    let prepared = {
        let mut ps = state.player_state.lock();
        prepare_advance_previous_state(&mut ps, &state.playback_generation)
    };

    match prepared {
        PreparedPreviousAction::RewindToStart {
            clamped,
            playing,
            track_opt,
            duration_secs,
            snap,
        } => {
            if has_loaded_stream {
                state.audio.send(AudioCommand::Seek(clamped));
            }
            state.update_smtc_playback(playing, clamped);
            if let Some(track) = track_opt {
                state
                    .discord
                    .update_track(track, playing, clamped, duration_secs);
            }
            state.persist_session();
            let _ = app.emit("player:state", snap.clone());
            Ok(snap)
        }
        PreparedPreviousAction::PlayPrepared {
            track,
            generation,
            snap,
        } => {
            state.current_streams.lock().clear();
            state.audio.send(AudioCommand::Stop);
            state.update_smtc_metadata(&track);
            let _ = app.emit("player:state", snap);
            tokio::time::sleep(MANUAL_SKIP_SETTLE_DELAY).await;
            if !state.is_playback_generation_current(generation) {
                return Ok(state.player_state.lock().clone());
            }
            state.push_recent(track.clone());
            resolve_and_load_prepared_track(app, state, track, generation).await
        }
        PreparedPreviousAction::Noop(snap) => Ok(snap),
    }
}

#[tauri::command]
pub async fn play_next_track(
    app: AppHandle,
    state: State<'_, SharedAppState>,
) -> Result<PlayerStateSnapshot, String> {
    advance_playback_next(app, state.inner().clone(), false).await
}

#[tauri::command]
pub async fn play_previous_track(
    app: AppHandle,
    state: State<'_, SharedAppState>,
) -> Result<PlayerStateSnapshot, String> {
    advance_playback_previous(app, state.inner().clone()).await
}

#[tauri::command]
pub fn enqueue_track(
    app: AppHandle,
    state: State<'_, SharedAppState>,
    track: TrackItem,
    play_next: bool,
) -> Result<PlayerStateSnapshot, String> {
    if !ytm::is_valid_youtube_id(&track.video_id) {
        return Err("Invalid YouTube video ID".into());
    }
    let snap = {
        let mut ps = state.player_state.lock();
        apply_enqueue_track(&mut ps, track, play_next);
        ps.clone()
    };
    state.persist_session();
    let _ = app.emit("player:state", snap.clone());
    Ok(snap)
}

#[tauri::command]
pub fn remove_from_queue(
    app: AppHandle,
    state: State<'_, SharedAppState>,
    index: usize,
) -> PlayerStateSnapshot {
    let (mutated, snap) = {
        let mut ps = state.player_state.lock();
        let mutated = apply_remove_from_queue(&mut ps, index);
        (mutated, ps.clone())
    };
    if mutated {
        state.persist_session();
        let _ = app.emit("player:state", snap.clone());
    }
    snap
}

#[tauri::command]
pub fn reorder_queue(
    app: AppHandle,
    state: State<'_, SharedAppState>,
    from_index: usize,
    to_index: usize,
) -> PlayerStateSnapshot {
    let (mutated, snap) = {
        let mut ps = state.player_state.lock();
        let mutated = apply_reorder_queue(&mut ps, from_index, to_index);
        (mutated, ps.clone())
    };
    if mutated {
        state.persist_session();
        let _ = app.emit("player:state", snap.clone());
    }
    snap
}

#[tauri::command]
pub fn clear_upcoming_queue(
    app: AppHandle,
    state: State<'_, SharedAppState>,
) -> PlayerStateSnapshot {
    let (mutated, snap) = {
        let mut ps = state.player_state.lock();
        let mutated = apply_clear_upcoming_queue(&mut ps);
        (mutated, ps.clone())
    };
    if mutated {
        state.persist_session();
        let _ = app.emit("player:state", snap.clone());
    }
    snap
}

/// Like or unlike a track directly on YouTube Music (`WEB_REMIX`).
#[tauri::command]
pub async fn set_track_like(
    state: State<'_, SharedAppState>,
    video_id: String,
    liked: bool,
) -> Result<bool, String> {
    let Some(cookie) = state.auth.get_ytm_cookie().await else {
        return Err("Sign in with YouTube Music to like songs.".into());
    };
    let dnt_cfg = state.config.lock().do_not_track.clone();
    ytm::set_track_like(&state.http, &cookie, &video_id, liked, &dnt_cfg, &state.dnt).await?;
    state.fetch_cache.lock().invalidate_library();
    Ok(liked)
}

/// Resolve and load a restored paused track from its saved timestamp on the first Play press.
pub async fn resume_restored_track(app: AppHandle, state: SharedAppState) {
    let (track, start_secs) = {
        let ps = state.player_state.lock();
        let Some(track) = ps.current_track.clone() else {
            return;
        };
        (track, ps.position_secs.max(0.0))
    };

    if !ytm::is_valid_youtube_id(&track.video_id) {
        let snap = {
            let mut ps = state.player_state.lock();
            ps.is_buffering = false;
            ps.is_playing = false;
            ps.error_message = Some("Invalid YouTube video ID".into());
            ps.clone()
        };
        let _ = app.emit("player:state", snap);
        return;
    }

    let generation = state.next_playback_generation();
    let (q_cfg, sb_cfg, dnt_cfg, cache_enabled) = {
        let cfg = state.config.lock();
        (
            cfg.quality_changer.clone(),
            cfg.sponsorblock.clone(),
            cfg.do_not_track.clone(),
            cfg.audio_cache.enabled,
        )
    };

    let cache_lookup = if cache_enabled {
        state.audio_cache.get_for_quality(&track.video_id, &q_cfg)
    } else {
        CacheLookup::Miss
    };

    let (stream_res, local_path, segments) = match cache_lookup {
        CacheLookup::ExactHit(cached_path, cached_stream) => {
            let available = vec![cached_stream.info.clone()];
            (
                Ok((cached_stream, available)),
                Some(cached_path),
                Vec::new(),
            )
        }
        CacheLookup::StaleQualityHit(fallback_path, fallback_stream) => {
            let is_logged_in = state.auth.get_state().await.is_logged_in;
            let (res, segs) = tokio::join!(
                ytm::resolve_audio_streams(
                    &state.http,
                    &state.rustypipe,
                    &track.video_id,
                    &q_cfg,
                    is_logged_in
                ),
                sponsorblock::fetch_segments(
                    &state.http,
                    &track.video_id,
                    &sb_cfg,
                    &dnt_cfg,
                    &state.dnt
                )
            );
            match res {
                Ok(ok) => (Ok(ok), None, segs),
                Err(err) => {
                    tracing::debug!(
                        "Live stream resolution failed for {} ({err}); falling back to cached audio",
                        track.video_id
                    );
                    let available = vec![fallback_stream.info.clone()];
                    (Ok((fallback_stream, available)), Some(fallback_path), segs)
                }
            }
        }
        CacheLookup::Miss => {
            let is_logged_in = state.auth.get_state().await.is_logged_in;
            let (res, segs) = tokio::join!(
                ytm::resolve_audio_streams(
                    &state.http,
                    &state.rustypipe,
                    &track.video_id,
                    &q_cfg,
                    is_logged_in
                ),
                sponsorblock::fetch_segments(
                    &state.http,
                    &track.video_id,
                    &sb_cfg,
                    &dnt_cfg,
                    &state.dnt
                )
            );
            (res, None, segs)
        }
    };

    if !state.is_playback_generation_current(generation) {
        return;
    }

    match stream_res {
        Ok((chosen, available)) => {
            let final_dur = if chosen.duration_secs > 1.0 {
                chosen.duration_secs
            } else {
                track.duration_secs as f64
            };
            let clamped_start = if final_dur > 3.0 && start_secs >= final_dur - 2.0 {
                0.0
            } else {
                start_secs
            };

            let snap = {
                let mut ps = state.player_state.lock();
                if !state.is_playback_generation_current(generation) {
                    return;
                }
                ps.is_buffering = false;
                ps.is_playing = true;
                ps.position_secs = clamped_start;
                if final_dur > 1.0 {
                    ps.duration_secs = final_dur;
                }
                ps.active_stream = Some(chosen.info.clone());
                ps.available_streams = available;
                ps.sponsor_segments = segments.clone();
                ps.error_message = None;
                ps.clone()
            };

            let is_cache_hit = local_path.is_some();
            let had_segments = !segments.is_empty();
            if !state.is_playback_generation_current(generation) {
                return;
            }
            *state.current_streams.lock() = vec![chosen.clone()];
            state.audio.send(AudioCommand::SetSponsorSegments(segments));
            state.audio.send(AudioCommand::Load {
                generation,
                stream: chosen.clone(),
                local_path,
                start_secs: clamped_start,
                auto_play: true,
            });
            if is_cache_hit {
                if !had_segments {
                    spawn_opportunistic_sponsorblock(
                        app.clone(),
                        state.clone(),
                        track.video_id.clone(),
                        generation,
                        sb_cfg,
                        dnt_cfg,
                    );
                }
            } else if cache_enabled {
                spawn_background_cache_download(&state, track.video_id.clone(), chosen, q_cfg);
            }
            state.update_smtc_metadata(&track);
            state.update_smtc_playback(true, clamped_start);
            state
                .discord
                .update_track(track, true, clamped_start, snap.duration_secs);
            state.persist_session();
            let _ = app.emit("player:state", snap);
        }
        Err(err) => {
            let snap = {
                let mut ps = state.player_state.lock();
                if !state.is_playback_generation_current(generation) {
                    return;
                }
                ps.is_buffering = false;
                ps.is_playing = false;
                ps.error_message = Some(err);
                ps.clone()
            };
            state.update_smtc_playback(false, snap.position_secs);
            let _ = app.emit("player:state", snap);
        }
    }
}

#[tauri::command]
pub fn toggle_play_pause(app: AppHandle, state: State<'_, SharedAppState>) -> PlayerStateSnapshot {
    let needs_cold_load = state.current_streams.lock().is_empty();
    let transition = {
        let mut ps = state.player_state.lock();
        let Some(transition) = apply_toggle_play_pause_state(&mut ps, needs_cold_load) else {
            return ps.clone();
        };
        if !transition.next_playing && transition.cancelled_buffering {
            let _ = state.next_playback_generation();
        }
        transition
    };

    if transition.next_playing && needs_cold_load {
        let app_h = app.clone();
        let st = state.inner().clone();
        tauri::async_runtime::spawn(async move {
            resume_restored_track(app_h, st).await;
        });
    } else {
        state.audio.send(if transition.next_playing {
            AudioCommand::Play
        } else {
            AudioCommand::Pause
        });
        state.update_smtc_playback(transition.next_playing, transition.position_secs);
        state.discord.update_track(
            transition.track,
            transition.next_playing,
            transition.position_secs,
            transition.duration_secs,
        );
        if !transition.next_playing {
            state.persist_session();
        }
    }

    let snap = state.player_state.lock().clone();
    let _ = app.emit("player:state", snap.clone());
    snap
}

#[tauri::command]
pub fn seek_to(
    app: AppHandle,
    state: State<'_, SharedAppState>,
    seconds: f64,
) -> PlayerStateSnapshot {
    let has_loaded_stream = !state.current_streams.lock().is_empty();
    let (clamped, playing, track_opt, dur) = {
        let mut ps = state.player_state.lock();
        apply_seek_state(&mut ps, seconds)
    };
    if has_loaded_stream {
        state.audio.send(AudioCommand::Seek(clamped));
    }
    state.update_smtc_playback(playing, clamped);
    if let Some(track) = track_opt {
        state.discord.update_track(track, playing, clamped, dur);
    }
    state.persist_session();
    let snap = state.player_state.lock().clone();
    let _ = app.emit("player:state", snap.clone());
    snap
}

#[tauri::command]
pub fn set_volume(
    app: AppHandle,
    state: State<'_, SharedAppState>,
    volume_percent: f32,
    muted: Option<bool>,
) -> PlayerStateSnapshot {
    let is_muted = muted.unwrap_or_else(|| state.player_state.lock().is_muted);
    state.apply_volume(volume_percent, is_muted);
    state.inner().schedule_persist_config();
    let snap = state.player_state.lock().clone();
    let _ = app.emit("player:state", snap.clone());
    snap
}

#[tauri::command]
pub fn step_precise_volume(
    app: AppHandle,
    state: State<'_, SharedAppState>,
    increase: bool,
) -> f32 {
    let (cur, step) = {
        let ps = state.player_state.lock();
        let cfg = state.config.lock();
        (ps.volume_percent, cfg.precise_volume.step_percent)
    };
    let next = step_volume(cur, step, increase);
    state.apply_volume(next, false);
    state.inner().schedule_persist_config();
    let _ = app.emit("volume:hud", next);
    let _ = app.emit("player:state", state.player_state.lock().clone());
    next
}

#[tauri::command]
pub fn undo_sponsor_skip(state: State<'_, SharedAppState>, uuid: String, from_secs: f64) {
    if let Some((clean_uuid, clean_secs)) = sanitize_undo_sponsor_skip(uuid, from_secs) {
        state.audio.send(AudioCommand::UndoSponsorSkip {
            uuid: clean_uuid,
            seek_to_secs: clean_secs,
        });
    }
}

#[tauri::command]
pub async fn switch_audio_quality(
    app: AppHandle,
    state: State<'_, SharedAppState>,
    preference: QualityPreference,
) -> Result<PlayerStateSnapshot, String> {
    {
        let mut cfg = state.config.lock();
        cfg.quality_changer.preference = preference;
    }
    state.persist_config();
    let _ = app.emit("config:updated", state.config.lock().clone());

    let track_opt = state.player_state.lock().current_track.clone();

    if let Some(track) = track_opt {
        if !ytm::is_valid_youtube_id(&track.video_id) {
            return Err("Invalid YouTube video ID".into());
        }
        let before_generation = state.current_playback_generation();
        let is_logged_in = state.auth.get_state().await.is_logged_in;
        let q_cfg = state.config.lock().quality_changer.clone();
        let stream_res = ytm::resolve_audio_streams(
            &state.http,
            &state.rustypipe,
            &track.video_id,
            &q_cfg,
            is_logged_in,
        )
        .await;

        if !state.is_playback_generation_current(before_generation) {
            return Ok(state.player_state.lock().clone());
        }

        match stream_res {
            Ok((chosen, available)) => {
                let (next_generation, live_pos, was_playing) = {
                    let mut ps = state.player_state.lock();
                    if ps
                        .current_track
                        .as_ref()
                        .is_none_or(|t| t.video_id != track.video_id)
                    {
                        return Ok(ps.clone());
                    }
                    let Some(next_generation) =
                        state.advance_playback_generation_if_current(before_generation)
                    else {
                        return Ok(ps.clone());
                    };
                    ps.active_stream = Some(chosen.info.clone());
                    ps.available_streams = available;
                    (next_generation, ps.position_secs, ps.is_playing)
                };
                let cache_enabled = state.config.lock().audio_cache.enabled;
                if !state.is_playback_generation_current(next_generation) {
                    return Ok(state.player_state.lock().clone());
                }
                *state.current_streams.lock() = vec![chosen.clone()];
                state.audio.send(AudioCommand::Load {
                    generation: next_generation,
                    stream: chosen.clone(),
                    local_path: None,
                    start_secs: live_pos,
                    auto_play: was_playing,
                });
                if cache_enabled {
                    spawn_background_cache_download(
                        state.inner(),
                        track.video_id.clone(),
                        chosen,
                        q_cfg,
                    );
                }
            }
            Err(err) => {
                return Err(format!(
                    "Saved quality preference, but stream reload failed: {err}"
                ));
            }
        }
    }

    let snap = state.player_state.lock().clone();
    let _ = app.emit("player:state", snap.clone());
    Ok(snap)
}

#[tauri::command]
pub fn set_repeat_shuffle(
    app: AppHandle,
    state: State<'_, SharedAppState>,
    repeat_mode: Option<String>,
    shuffle: Option<bool>,
) -> PlayerStateSnapshot {
    {
        let mut ps = state.player_state.lock();
        apply_repeat_shuffle_state(&mut ps, repeat_mode, shuffle);
    }
    let snap = state.player_state.lock().clone();
    state.persist_session();
    let _ = app.emit("player:state", snap.clone());
    snap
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
pub fn clear_audio_cache(state: State<'_, SharedAppState>) -> AudioCacheStats {
    state.audio_cache.clear()
}

#[cfg(test)]
mod tests {
    use super::{
        NextQueueAction, PreparedNextAction, PreparedPreviousAction, apply_clear_upcoming_queue,
        apply_enqueue_track, apply_pause_state, apply_play_track_state, apply_remove_from_queue,
        apply_reorder_queue, apply_repeat_shuffle_state, apply_seek_state, apply_stop_state,
        apply_toggle_play_pause_state, merge_config_update, prepare_advance_next_state,
        prepare_advance_previous_state, select_next_queue_index, select_prev_queue_index,
        should_rewind_instead_of_previous,
    };
    use crate::config::AppConfig;
    use crate::models::{PlayerStateSnapshot, SponsorSegment, TrackItem};
    use crate::state::PlaybackGeneration;

    fn make_track(id: &str, duration_secs: u32) -> TrackItem {
        TrackItem {
            video_id: id.into(),
            title: format!("Title {id}"),
            artist: "Artist".into(),
            artist_id: None,
            album: None,
            album_id: None,
            duration_secs,
            thumbnail_url: String::new(),
        }
    }

    #[test]
    fn play_track_state_clamps_queue_index_handles_empty_queue_and_clears_transient_fields() {
        let track_a = make_track("dQw4w9WgXcQ", 213);
        let track_b = make_track("9bZkp7q19f0", 252);
        let mut ps = PlayerStateSnapshot {
            position_secs: 42.5,
            error_message: Some("previous stream error".into()),
            sponsor_segments: vec![SponsorSegment {
                uuid: "seg-1".into(),
                category: "sponsor".into(),
                start: 10.0,
                end: 20.0,
            }],
            ..Default::default()
        };

        // Out-of-bounds queue_index clamps to last queue element and transient fields reset.
        apply_play_track_state(
            &mut ps,
            &track_b,
            Some(vec![track_a.clone(), track_b.clone()]),
            Some(99),
        );
        assert_eq!(
            ps.current_track.as_ref().map(|t| t.video_id.as_str()),
            Some("9bZkp7q19f0")
        );
        assert!(ps.is_buffering);
        assert!(ps.is_playing);
        assert_eq!(ps.position_secs, 0.0);
        assert_eq!(ps.duration_secs, 252.0);
        assert!(ps.error_message.is_none());
        assert!(ps.sponsor_segments.is_empty());
        assert_eq!(ps.queue.len(), 2);
        assert_eq!(ps.queue_index, 1);

        // Explicit empty queue falls back to a single-track queue containing the played track.
        apply_play_track_state(&mut ps, &track_a, Some(Vec::new()), Some(5));
        assert_eq!(ps.queue.len(), 1);
        assert_eq!(ps.queue[0].video_id, "dQw4w9WgXcQ");
        assert_eq!(ps.queue_index, 0);

        // Omitting queue when existing queue is non-empty preserves existing queue and queue_index.
        ps.queue = vec![track_a.clone(), track_b.clone()];
        ps.queue_index = 1;
        apply_play_track_state(&mut ps, &track_a, None, None);
        assert_eq!(ps.queue.len(), 2);
        assert_eq!(ps.queue_index, 1);

        // Omitting queue when existing queue is empty initializes a single-track queue.
        ps.queue.clear();
        apply_play_track_state(&mut ps, &track_b, None, None);
        assert_eq!(ps.queue.len(), 1);
        assert_eq!(ps.queue[0].video_id, "9bZkp7q19f0");
        assert_eq!(ps.queue_index, 0);
    }

    #[test]
    fn toggle_play_pause_state_handles_idle_normal_and_cold_resume_transitions() {
        let mut idle = PlayerStateSnapshot::default();
        assert!(apply_toggle_play_pause_state(&mut idle, true).is_none());
        assert!(!idle.is_playing);
        assert!(!idle.is_buffering);

        let track = make_track("dQw4w9WgXcQ", 213);
        let mut ps = PlayerStateSnapshot {
            current_track: Some(track),
            is_playing: false,
            is_buffering: false,
            position_secs: 35.0,
            duration_secs: 213.0,
            error_message: Some("stale error".into()),
            ..Default::default()
        };

        // Cold resume: paused -> playing with empty stream sets buffering and clears stale error.
        let cold = apply_toggle_play_pause_state(&mut ps, true).expect("active track transition");
        assert!(cold.next_playing);
        assert!(!cold.cancelled_buffering);
        assert_eq!(cold.track.video_id, "dQw4w9WgXcQ");
        assert_eq!(cold.position_secs, 35.0);
        assert_eq!(cold.duration_secs, 213.0);
        assert!(ps.is_playing);
        assert!(ps.is_buffering);
        assert!(ps.error_message.is_none());

        // Pausing while buffering clears is_buffering and signals cancellation.
        let paused_while_buffering =
            apply_toggle_play_pause_state(&mut ps, true).expect("pause while buffering transition");
        assert!(!paused_while_buffering.next_playing);
        assert!(paused_while_buffering.cancelled_buffering);
        assert!(!ps.is_playing);
        assert!(!ps.is_buffering);

        // Normal resume (stream already loaded): paused -> playing keeps buffering false.
        let warm = apply_toggle_play_pause_state(&mut ps, false).expect("warm resume transition");
        assert!(warm.next_playing);
        assert!(!warm.cancelled_buffering);
        assert!(ps.is_playing);
        assert!(!ps.is_buffering);

        // Normal pause: playing -> paused does not trigger cold-load buffering or cancellation.
        let normal_pause = apply_toggle_play_pause_state(&mut ps, false).expect("pause transition");
        assert!(!normal_pause.next_playing);
        assert!(!normal_pause.cancelled_buffering);
        assert!(!ps.is_playing);
        assert!(!ps.is_buffering);

        // apply_pause_state clears is_playing/is_buffering and reports cancelled buffering accurately.
        ps.is_playing = true;
        ps.is_buffering = false;
        assert!(!apply_pause_state(&mut ps));
        assert!(!ps.is_playing);
        assert!(!ps.is_buffering);

        ps.is_playing = true;
        ps.is_buffering = true;
        assert!(apply_pause_state(&mut ps));
        assert!(!ps.is_playing);
        assert!(!ps.is_buffering);

        // apply_stop_state clears is_playing, is_buffering, and resets position_secs to 0.0.
        ps.is_playing = true;
        ps.is_buffering = true;
        ps.position_secs = 92.5;
        apply_stop_state(&mut ps);
        assert!(!ps.is_playing);
        assert!(!ps.is_buffering);
        assert_eq!(ps.position_secs, 0.0);
    }

    #[test]
    fn seek_state_clamps_negative_and_non_finite_positions() {
        let track = make_track("dQw4w9WgXcQ", 200);
        let mut ps = PlayerStateSnapshot {
            current_track: Some(track),
            is_playing: true,
            position_secs: 50.0,
            duration_secs: 200.0,
            ..Default::default()
        };

        let (clamped, playing, track_opt, dur) = apply_seek_state(&mut ps, 75.25);
        assert_eq!(clamped, 75.25);
        assert_eq!(ps.position_secs, 75.25);
        assert!(playing);
        assert_eq!(
            track_opt.as_ref().map(|t| t.video_id.as_str()),
            Some("dQw4w9WgXcQ")
        );
        assert_eq!(dur, 200.0);

        let (neg, _, _, _) = apply_seek_state(&mut ps, -12.5);
        assert_eq!(neg, 0.0);
        assert_eq!(ps.position_secs, 0.0);

        let (nan, _, _, _) = apply_seek_state(&mut ps, f64::NAN);
        assert_eq!(nan, 0.0);
        assert_eq!(ps.position_secs, 0.0);

        let (inf, _, _, _) = apply_seek_state(&mut ps, f64::INFINITY);
        assert_eq!(inf, 0.0);
        assert_eq!(ps.position_secs, 0.0);

        let (neg_inf, _, _, _) = apply_seek_state(&mut ps, f64::NEG_INFINITY);
        assert_eq!(neg_inf, 0.0);
        assert_eq!(ps.position_secs, 0.0);
    }

    #[test]
    fn repeat_shuffle_state_updates_only_specified_fields() {
        let mut ps = PlayerStateSnapshot {
            repeat_mode: "off".into(),
            shuffle: false,
            ..Default::default()
        };

        apply_repeat_shuffle_state(&mut ps, Some("one".into()), None);
        assert_eq!(ps.repeat_mode, "one");
        assert!(!ps.shuffle);

        apply_repeat_shuffle_state(&mut ps, None, Some(true));
        assert_eq!(ps.repeat_mode, "one");
        assert!(ps.shuffle);

        apply_repeat_shuffle_state(&mut ps, Some("all".into()), Some(false));
        assert_eq!(ps.repeat_mode, "all");
        assert!(!ps.shuffle);

        apply_repeat_shuffle_state(&mut ps, None, None);
        assert_eq!(ps.repeat_mode, "all");
        assert!(!ps.shuffle);
    }

    #[test]
    fn enqueue_track_play_next_inserts_after_active_and_append_adds_to_end() {
        let track_a = make_track("aaaaaaaaaaa", 180);
        let track_b = make_track("bbbbbbbbbbb", 200);
        let track_c = make_track("ccccccccccc", 210);
        let track_d = make_track("ddddddddddd", 220);

        // Empty queue initializes queue_index = 0
        let mut ps = PlayerStateSnapshot::default();
        apply_enqueue_track(&mut ps, track_a.clone(), true);
        assert_eq!(ps.queue.len(), 1);
        assert_eq!(ps.queue[0].video_id, "aaaaaaaaaaa");
        assert_eq!(ps.queue_index, 0);

        // Append adds to end
        apply_enqueue_track(&mut ps, track_b.clone(), false);
        assert_eq!(
            ps.queue
                .iter()
                .map(|t| t.video_id.as_str())
                .collect::<Vec<_>>(),
            vec!["aaaaaaaaaaa", "bbbbbbbbbbb"]
        );

        // Play next inserts immediately after active track (index 0 -> index 1)
        apply_enqueue_track(&mut ps, track_c.clone(), true);
        assert_eq!(
            ps.queue
                .iter()
                .map(|t| t.video_id.as_str())
                .collect::<Vec<_>>(),
            vec!["aaaaaaaaaaa", "ccccccccccc", "bbbbbbbbbbb"]
        );
        assert_eq!(ps.queue_index, 0);

        // When queue_index is at the end, play_next clamps and appends cleanly
        ps.queue_index = 2;
        apply_enqueue_track(&mut ps, track_d.clone(), true);
        assert_eq!(
            ps.queue
                .iter()
                .map(|t| t.video_id.as_str())
                .collect::<Vec<_>>(),
            vec!["aaaaaaaaaaa", "ccccccccccc", "bbbbbbbbbbb", "ddddddddddd"]
        );
        assert_eq!(ps.queue_index, 2);
    }

    #[test]
    fn remove_from_queue_preserves_active_track_and_adjusts_queue_index() {
        let t0 = make_track("00000000000", 180);
        let t1 = make_track("11111111111", 180);
        let t2 = make_track("22222222222", 180);
        let t3 = make_track("33333333333", 180);
        let mut ps = PlayerStateSnapshot {
            queue: vec![t0, t1, t2, t3],
            queue_index: 1,
            ..Default::default()
        };

        // Out-of-bounds and active item cannot be removed
        assert!(!apply_remove_from_queue(&mut ps, 4));
        assert!(!apply_remove_from_queue(&mut ps, 1));
        assert_eq!(ps.queue.len(), 4);
        assert_eq!(ps.queue_index, 1);

        // Removing an upcoming track preserves queue_index
        assert!(apply_remove_from_queue(&mut ps, 2));
        assert_eq!(
            ps.queue
                .iter()
                .map(|t| t.video_id.as_str())
                .collect::<Vec<_>>(),
            vec!["00000000000", "11111111111", "33333333333"]
        );
        assert_eq!(ps.queue_index, 1);
        assert_eq!(ps.queue[ps.queue_index].video_id, "11111111111");

        // Removing a past track decrements queue_index to keep active item intact
        assert!(apply_remove_from_queue(&mut ps, 0));
        assert_eq!(
            ps.queue
                .iter()
                .map(|t| t.video_id.as_str())
                .collect::<Vec<_>>(),
            vec!["11111111111", "33333333333"]
        );
        assert_eq!(ps.queue_index, 0);
        assert_eq!(ps.queue[ps.queue_index].video_id, "11111111111");
    }

    #[test]
    fn reorder_queue_moves_items_and_tracks_active_index_across_directions() {
        let t0 = make_track("00000000000", 180);
        let t1 = make_track("11111111111", 180);
        let t2 = make_track("22222222222", 180);
        let t3 = make_track("33333333333", 180);
        let mut ps = PlayerStateSnapshot {
            queue: vec![t0, t1, t2, t3],
            queue_index: 1,
            ..Default::default()
        };

        // Invalid and no-op moves return false
        assert!(!apply_reorder_queue(&mut ps, 1, 1));
        assert!(!apply_reorder_queue(&mut ps, 4, 0));
        assert!(!apply_reorder_queue(&mut ps, 0, 4));

        // Reorder purely within upcoming tracks (2 <-> 3) keeps queue_index unchanged
        assert!(apply_reorder_queue(&mut ps, 3, 2));
        assert_eq!(
            ps.queue
                .iter()
                .map(|t| t.video_id.as_str())
                .collect::<Vec<_>>(),
            vec!["00000000000", "11111111111", "33333333333", "22222222222"]
        );
        assert_eq!(ps.queue_index, 1);
        assert_eq!(ps.queue[ps.queue_index].video_id, "11111111111");

        // Move item from before active to after active (0 -> 2): active shifts left (1 -> 0)
        assert!(apply_reorder_queue(&mut ps, 0, 2));
        assert_eq!(
            ps.queue
                .iter()
                .map(|t| t.video_id.as_str())
                .collect::<Vec<_>>(),
            vec!["11111111111", "33333333333", "00000000000", "22222222222"]
        );
        assert_eq!(ps.queue_index, 0);
        assert_eq!(ps.queue[ps.queue_index].video_id, "11111111111");

        // Move active item itself (0 -> 2): queue_index follows to 2
        assert!(apply_reorder_queue(&mut ps, 0, 2));
        assert_eq!(
            ps.queue
                .iter()
                .map(|t| t.video_id.as_str())
                .collect::<Vec<_>>(),
            vec!["33333333333", "00000000000", "11111111111", "22222222222"]
        );
        assert_eq!(ps.queue_index, 2);
        assert_eq!(ps.queue[ps.queue_index].video_id, "11111111111");

        // Move item from after active to before active (3 -> 1): active shifts right (2 -> 3)
        assert!(apply_reorder_queue(&mut ps, 3, 1));
        assert_eq!(
            ps.queue
                .iter()
                .map(|t| t.video_id.as_str())
                .collect::<Vec<_>>(),
            vec!["33333333333", "22222222222", "00000000000", "11111111111"]
        );
        assert_eq!(ps.queue_index, 3);
        assert_eq!(ps.queue[ps.queue_index].video_id, "11111111111");
    }

    #[test]
    fn clear_upcoming_queue_keeps_current_and_past_tracks_only() {
        let mut empty = PlayerStateSnapshot::default();
        assert!(!apply_clear_upcoming_queue(&mut empty));

        let t0 = make_track("00000000000", 180);
        let t1 = make_track("11111111111", 180);
        let t2 = make_track("22222222222", 180);
        let t3 = make_track("33333333333", 180);
        let mut ps = PlayerStateSnapshot {
            queue: vec![t0, t1, t2, t3],
            queue_index: 1,
            ..Default::default()
        };

        assert!(apply_clear_upcoming_queue(&mut ps));
        assert_eq!(
            ps.queue
                .iter()
                .map(|t| t.video_id.as_str())
                .collect::<Vec<_>>(),
            vec!["00000000000", "11111111111"]
        );
        assert_eq!(ps.queue_index, 1);

        // Second call is a no-op because no upcoming items remain
        assert!(!apply_clear_upcoming_queue(&mut ps));
        assert_eq!(ps.queue.len(), 2);
    }

    #[test]
    fn merge_config_update_preserves_live_volume_and_gates_unrelated_side_effects() {
        let mut prev = AppConfig::default();
        prev.precise_volume.saved_volume = 28.0;

        // Toggling ambient video backdrop with a stale frontend saved_volume must NOT jump volume
        // or trigger EQ / Discord updates.
        let mut incoming = prev.clone();
        incoming.precise_volume.saved_volume = 65.0; // stale frontend snapshot
        incoming.synced_lyrics.ambient_backdrop = !prev.synced_lyrics.ambient_backdrop;

        let (merged, effects) = merge_config_update(&prev, incoming);
        assert_eq!(merged.precise_volume.saved_volume, 28.0);
        assert_eq!(
            merged.synced_lyrics.ambient_backdrop,
            !prev.synced_lyrics.ambient_backdrop
        );
        assert!(!effects.eq_changed);
        assert!(!effects.volume_curve_changed);
        assert!(!effects.discord_changed);
        assert!(!effects.cache_enabled_changed);
        assert!(!effects.cache_budget_changed);
        assert!(!effects.autostart_changed);
        assert!(!effects.global_shortcuts_changed);

        // Changing exponential_curve sets volume_curve_changed while still preserving live volume.
        let mut curve_change = merged.clone();
        curve_change.precise_volume.saved_volume = 99.0;
        curve_change.precise_volume.exponential_curve = !merged.precise_volume.exponential_curve;
        curve_change.equalizer.preamp_db = -3.0;
        curve_change.discord.enabled = !merged.discord.enabled;

        let (merged2, effects2) = merge_config_update(&merged, curve_change);
        assert_eq!(merged2.precise_volume.saved_volume, 28.0);
        assert!(effects2.volume_curve_changed);
        assert!(effects2.eq_changed);
        assert!(effects2.discord_changed);
    }

    #[test]
    fn select_next_queue_index_handles_sequential_repeat_shuffle_and_radio_expansion() {
        // Empty queue always stops
        assert_eq!(
            select_next_queue_index(0, 0, false, "all", true, 42),
            NextQueueAction::Stop
        );

        // Sequential progression
        assert_eq!(
            select_next_queue_index(3, 0, false, "off", false, 0),
            NextQueueAction::PlayIndex(1)
        );
        assert_eq!(
            select_next_queue_index(3, 1, false, "off", false, 0),
            NextQueueAction::PlayIndex(2)
        );

        // End of queue: repeat off + radio off -> Stop
        assert_eq!(
            select_next_queue_index(3, 2, false, "off", false, 0),
            NextQueueAction::Stop
        );

        // End of queue: repeat off + radio on -> ExpandRadio
        assert_eq!(
            select_next_queue_index(3, 2, false, "off", true, 0),
            NextQueueAction::ExpandRadio
        );

        // End of queue: repeat all wraps to 0 (even if radio is enabled)
        assert_eq!(
            select_next_queue_index(3, 2, false, "all", true, 0),
            NextQueueAction::PlayIndex(0)
        );

        // Manual next while repeat_mode == "one" still advances sequentially and stops/expands at end
        assert_eq!(
            select_next_queue_index(3, 0, false, "one", false, 0),
            NextQueueAction::PlayIndex(1)
        );
        assert_eq!(
            select_next_queue_index(3, 2, false, "one", false, 0),
            NextQueueAction::Stop
        );

        // Shuffle with 2 tracks never picks current index even when rng_seed % len == current
        assert_eq!(
            select_next_queue_index(2, 0, true, "off", false, 0),
            NextQueueAction::PlayIndex(1)
        );
        assert_eq!(
            select_next_queue_index(2, 0, true, "off", false, 1),
            NextQueueAction::PlayIndex(1)
        );
        assert_eq!(
            select_next_queue_index(2, 1, true, "off", false, 1),
            NextQueueAction::PlayIndex(0)
        );
        assert_eq!(
            select_next_queue_index(2, 1, true, "off", false, 2),
            NextQueueAction::PlayIndex(0)
        );

        // Shuffle with 5 tracks always picks a valid index != current
        for cur in 0..5 {
            for seed in 0..15u64 {
                match select_next_queue_index(5, cur, true, "off", false, seed) {
                    NextQueueAction::PlayIndex(idx) => {
                        assert!(idx < 5);
                        assert_ne!(idx, cur);
                    }
                    other => panic!("expected PlayIndex for shuffle, got {other:?}"),
                }
            }
        }

        // Shuffle with single-item queue falls back to repeat/radio/stop
        assert_eq!(
            select_next_queue_index(1, 0, true, "all", false, 0),
            NextQueueAction::PlayIndex(0)
        );
        assert_eq!(
            select_next_queue_index(1, 0, true, "off", true, 0),
            NextQueueAction::ExpandRadio
        );
        assert_eq!(
            select_next_queue_index(1, 0, true, "off", false, 0),
            NextQueueAction::Stop
        );
    }

    #[test]
    fn select_prev_queue_index_steps_back_wraps_on_repeat_all_and_clamps_at_zero() {
        assert_eq!(select_prev_queue_index(0, 0, "off"), None);
        assert_eq!(select_prev_queue_index(0, 0, "all"), None);

        assert_eq!(select_prev_queue_index(3, 2, "off"), Some(1));
        assert_eq!(select_prev_queue_index(3, 1, "off"), Some(0));
        assert_eq!(select_prev_queue_index(3, 0, "off"), Some(0));
        assert_eq!(select_prev_queue_index(3, 0, "one"), Some(0));
        assert_eq!(select_prev_queue_index(3, 0, "all"), Some(2));

        // Out-of-bounds queue_index clamps safely before stepping back
        assert_eq!(select_prev_queue_index(3, 99, "off"), Some(1));
        assert_eq!(select_prev_queue_index(1, 0, "all"), Some(0));
    }

    #[test]
    fn rapid_next_preparation_advances_monotonically_without_duplicate_indices() {
        let queue = vec![
            make_track("00000000000", 180),
            make_track("11111111111", 190),
            make_track("22222222222", 200),
            make_track("33333333333", 210),
        ];
        let mut ps = PlayerStateSnapshot {
            current_track: Some(queue[0].clone()),
            queue,
            queue_index: 0,
            is_playing: true,
            is_buffering: false,
            position_secs: 45.0,
            repeat_mode: "off".into(),
            ..Default::default()
        };
        let playback_generation = PlaybackGeneration::new();

        let mut seen_indices = Vec::new();
        let mut prev_gen = playback_generation.current();

        // Rapidly press Next 3 times -> 0 -> 1 -> 2 -> 3 with strictly increasing generation
        for expected_idx in 1..=3usize {
            match prepare_advance_next_state(&mut ps, &playback_generation, false, true, true, 0) {
                PreparedNextAction::PlayPrepared {
                    track,
                    generation,
                    snap,
                } => {
                    assert!(generation > prev_gen);
                    prev_gen = generation;
                    assert_eq!(snap.queue_index, expected_idx);
                    assert_eq!(ps.queue_index, expected_idx);
                    assert_eq!(track.video_id, format!("{expected_idx}").repeat(11));
                    assert!(snap.is_buffering);
                    assert!(snap.is_playing);
                    assert_eq!(snap.position_secs, 0.0);
                    assert_eq!(snap.queue.len(), 4);
                    seen_indices.push(snap.queue_index);
                }
                _ => panic!("expected PlayPrepared for index {expected_idx}"),
            }
        }
        assert_eq!(seen_indices, vec![1, 2, 3]);

        // Next at end of queue with auto_discover=true bumps generation and enters ExpandRadio
        match prepare_advance_next_state(&mut ps, &playback_generation, false, true, true, 0) {
            PreparedNextAction::ExpandRadio { generation, snap } => {
                assert!(generation > prev_gen);
                assert!(snap.is_buffering);
                assert!(snap.is_playing);
                assert_eq!(snap.position_secs, 0.0);
                assert_eq!(snap.queue_index, 3);
            }
            _ => panic!("expected ExpandRadio at end of queue"),
        }
    }

    #[test]
    fn previous_track_only_rewinds_when_not_buffering_and_past_threshold() {
        // Never rewind while buffering, even if position_secs > 3.5
        assert!(!should_rewind_instead_of_previous(true, 10.0));
        assert!(!should_rewind_instead_of_previous(true, 3.6));
        assert!(!should_rewind_instead_of_previous(true, 0.0));

        // When not buffering, rewind strictly past 3.5s
        assert!(!should_rewind_instead_of_previous(false, 0.0));
        assert!(!should_rewind_instead_of_previous(false, 3.5));
        assert!(should_rewind_instead_of_previous(false, 3.51));
        assert!(should_rewind_instead_of_previous(false, 42.0));

        let queue = vec![
            make_track("00000000000", 180),
            make_track("11111111111", 190),
            make_track("22222222222", 200),
        ];
        let mut ps = PlayerStateSnapshot {
            current_track: Some(queue[2].clone()),
            queue,
            queue_index: 2,
            is_playing: true,
            is_buffering: true,
            position_secs: 18.0, // stale high position while buffering
            repeat_mode: "off".into(),
            ..Default::default()
        };
        let playback_generation = PlaybackGeneration::new();

        // While buffering with position_secs > 3.5 -> steps back to index 1 instead of rewinding
        let gen1 = match prepare_advance_previous_state(&mut ps, &playback_generation) {
            PreparedPreviousAction::PlayPrepared {
                track,
                generation,
                snap,
            } => {
                assert_eq!(track.video_id, "11111111111");
                assert_eq!(snap.queue_index, 1);
                assert_eq!(ps.queue_index, 1);
                assert_eq!(snap.position_secs, 0.0);
                assert!(snap.is_buffering);
                generation
            }
            _ => panic!("expected PlayPrepared when buffering"),
        };

        // Once settled (!is_buffering) and past 3.5s -> rewinds to 0.0 without bumping generation
        ps.is_buffering = false;
        ps.position_secs = 12.0;
        match prepare_advance_previous_state(&mut ps, &playback_generation) {
            PreparedPreviousAction::RewindToStart { clamped, snap, .. } => {
                assert_eq!(clamped, 0.0);
                assert_eq!(snap.position_secs, 0.0);
                assert_eq!(snap.queue_index, 1);
                assert_eq!(playback_generation.current(), gen1);
            }
            _ => panic!("expected RewindToStart when settled past 3.5s"),
        }

        // Pressing Previous again at 0.0s -> steps back to index 0 and bumps generation
        match prepare_advance_previous_state(&mut ps, &playback_generation) {
            PreparedPreviousAction::PlayPrepared {
                track,
                generation,
                snap,
            } => {
                assert!(generation > gen1);
                assert_eq!(track.video_id, "00000000000");
                assert_eq!(snap.queue_index, 0);
            }
            _ => panic!("expected PlayPrepared at 0.0s"),
        }
    }

    #[test]
    fn repeat_mode_and_undo_sponsor_skip_reject_invalid_inputs() {
        let mut ps = PlayerStateSnapshot {
            repeat_mode: "all".into(),
            ..Default::default()
        };
        apply_repeat_shuffle_state(&mut ps, Some("  ONE ".into()), None);
        assert_eq!(ps.repeat_mode, "one");

        // Invalid repeat_mode strings are ignored without clobbering existing mode
        apply_repeat_shuffle_state(&mut ps, Some("infinite".into()), None);
        assert_eq!(ps.repeat_mode, "one");
        apply_repeat_shuffle_state(&mut ps, Some(String::new()), None);
        assert_eq!(ps.repeat_mode, "one");

        assert_eq!(
            super::sanitize_undo_sponsor_skip("  seg-123 ".into(), 12.5),
            Some(("seg-123".into(), 12.5))
        );
        assert!(super::sanitize_undo_sponsor_skip(String::new(), 12.5).is_none());
        assert!(super::sanitize_undo_sponsor_skip("x".repeat(129), 12.5).is_none());
        assert!(super::sanitize_undo_sponsor_skip("seg-1".into(), -0.1).is_none());
        assert!(super::sanitize_undo_sponsor_skip("seg-1".into(), f64::NAN).is_none());
        assert!(super::sanitize_undo_sponsor_skip("seg-1".into(), f64::INFINITY).is_none());
    }
}
