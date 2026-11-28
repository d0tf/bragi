use crate::audio::engine::AudioCommand;
use crate::config::{
    builtin_eq_presets, AppConfig, EqualizerConfig, EqPreset, LyricsProviderId, QualityPreference,
};
use crate::models::{
    AuthState, CollectionDetail, DeviceLoginPrompt, HomeShelf, LibraryData, LyricsResult,
    PlayerStateSnapshot, PrivacyStats, ShelfItem, TrackItem,
};
use crate::plugins::precise_volume::step_volume;
use crate::plugins::sponsorblock;
use crate::state::SharedAppState;
use crate::ytm;
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use tauri_plugin_opener::OpenerExt;

// --- Config & Settings ---

#[tauri::command]
pub fn get_config(state: State<'_, SharedAppState>) -> AppConfig {
    state.config.lock().clone()
}

#[tauri::command]
pub fn get_builtin_eq_presets() -> Vec<EqPreset> {
    builtin_eq_presets()
}

#[tauri::command]
pub fn update_config(
    app: AppHandle,
    state: State<'_, SharedAppState>,
    new_config: AppConfig,
) -> Result<AppConfig, String> {
    ytm::validate_yt_dlp_path(&new_config.quality_changer.yt_dlp_path)?;
    sponsorblock::validate_sponsorblock_url(&new_config.sponsorblock.api_url)?;

    let prev = state.config.lock().clone();
    *state.config.lock() = new_config.clone();
    state.persist_config();

    // Sync Equalizer DSP live
    state
        .audio
        .send(AudioCommand::UpdateEq(new_config.equalizer.clone()));

    // Sync Precise Volume curve/value live
    let muted = state.player_state.lock().is_muted;
    state.apply_volume(new_config.precise_volume.saved_volume, muted);

    // Sync Discord Rich Presence live
    state.discord.update_config(new_config.discord.clone());

    // Sync Windows Start-at-Login if changed
    if prev.general.start_at_login != new_config.general.start_at_login {
        let autostart = app.autolaunch();
        if new_config.general.start_at_login {
            let _ = autostart.enable();
        } else {
            let _ = autostart.disable();
        }
    }

    // Re-register global volume hotkeys if changed
    if prev.precise_volume.global_volume_up != new_config.precise_volume.global_volume_up
        || prev.precise_volume.global_volume_down != new_config.precise_volume.global_volume_down
    {
        sync_global_volume_shortcuts(&app, &state, &new_config);
    }

    let _ = app.emit("config:updated", new_config.clone());
    Ok(new_config)
}

#[tauri::command]
pub fn update_equalizer(
    app: AppHandle,
    state: State<'_, SharedAppState>,
    eq: EqualizerConfig,
) -> EqualizerConfig {
    state.config.lock().equalizer = eq.clone();
    state.persist_config();
    state.audio.send(AudioCommand::UpdateEq(eq.clone()));
    let _ = app.emit("config:updated", state.config.lock().clone());
    eq
}

pub fn sync_global_volume_shortcuts(app: &AppHandle, state: &SharedAppState, cfg: &AppConfig) {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();

    let up_key = cfg.precise_volume.global_volume_up.trim().to_string();
    if !up_key.is_empty() {
        let st = state.clone();
        let app_h = app.clone();
        let _ = gs.on_shortcut(up_key.as_str(), move |_app, _shortcut, event| {
            if event.state == ShortcutState::Pressed {
                let (cur, step, muted) = {
                    let ps = st.player_state.lock();
                    let cfg = st.config.lock();
                    (ps.volume_percent, cfg.precise_volume.step_percent, ps.is_muted)
                };
                let next = step_volume(cur, step, true);
                st.apply_volume(next, muted && next <= 0.0);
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
                    (ps.volume_percent, cfg.precise_volume.step_percent, ps.is_muted)
                };
                let next = step_volume(cur, step, false);
                st.apply_volume(next, muted && next <= 0.0);
                let _ = app_h.emit("volume:hud", next);
                let _ = app_h.emit("player:state", st.player_state.lock().clone());
            }
        });
    }
}

// --- Default Browser Authentication (Zero In-App Browser) ---

#[tauri::command]
pub async fn get_auth_state(state: State<'_, SharedAppState>) -> Result<AuthState, String> {
    Ok(state.auth.get_state().await)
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
    let _ = app.opener().open_url(&prompt.verification_url, None::<&str>);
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
    let cleared = state.auth.logout(&state.rustypipe).await;
    let _ = app.emit("auth:state-changed", cleared.clone());
    Ok(cleared)
}

// --- YouTube Music Browsing & Search ---

#[tauri::command]
pub async fn get_home_feed(state: State<'_, SharedAppState>) -> Result<Vec<HomeShelf>, String> {
    let is_logged_in = state.auth.get_state().await.is_logged_in;
    let dnt_cfg = state.config.lock().do_not_track.clone();
    let local_recent = state.local_recent.lock().clone();
    Ok(ytm::fetch_home_shelves(
        &state.http,
        &state.rustypipe,
        is_logged_in,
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
) -> Result<(Vec<TrackItem>, Vec<ShelfItem>), String> {
    let q = query.trim();
    if q.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let (tracks_res, colls_res) = tokio::join!(
        ytm::search_tracks(&state.rustypipe, q),
        ytm::search_collections(&state.rustypipe, q)
    );
    Ok((tracks_res.unwrap_or_default(), colls_res.unwrap_or_default()))
}

#[tauri::command]
pub async fn get_collection_detail(
    state: State<'_, SharedAppState>,
    id: String,
    kind: String,
) -> Result<CollectionDetail, String> {
    if !ytm::is_valid_youtube_id(&id) {
        return Err("Invalid collection ID".into());
    }
    let is_logged_in = state.auth.get_state().await.is_logged_in;
    ytm::get_collection(&state.http, &state.rustypipe, is_logged_in, &id, &kind).await
}

#[tauri::command]
pub async fn get_library_data(state: State<'_, SharedAppState>) -> Result<LibraryData, String> {
    let is_logged_in = state.auth.get_state().await.is_logged_in;
    let local_recent = state.local_recent.lock().clone();
    Ok(ytm::fetch_library(&state.http, &state.rustypipe, is_logged_in, local_recent).await)
}

// --- Playback, Queue, Quality Changer, Precise Volume & SponsorBlock ---

#[tauri::command]
pub fn get_player_state(state: State<'_, SharedAppState>) -> PlayerStateSnapshot {
    state.player_state.lock().clone()
}

#[tauri::command]
pub async fn play_track(
    app: AppHandle,
    state: State<'_, SharedAppState>,
    track: TrackItem,
    queue: Option<Vec<TrackItem>>,
    queue_index: Option<usize>,
) -> Result<PlayerStateSnapshot, String> {
    // Advance generation and update queue immediately
    let generation = {
        let mut ps = state.player_state.lock();
        let generation = state.next_playback_generation();
        ps.current_track = Some(track.clone());
        ps.is_buffering = true;
        ps.is_playing = true;
        ps.position_secs = 0.0;
        ps.duration_secs = track.duration_secs as f64;
        ps.error_message = None;
        ps.sponsor_segments.clear();
        if let Some(q) = queue {
            ps.queue = q;
            ps.queue_index = queue_index.unwrap_or(0);
        } else if ps.queue.is_empty() {
            ps.queue = vec![track.clone()];
            ps.queue_index = 0;
        }
        generation
    };
    state.push_recent(track.clone());
    state.update_smtc_metadata(&track);
    let _ = app.emit("player:state", state.player_state.lock().clone());

    let is_logged_in = state.auth.get_state().await.is_logged_in;
    let (quality_cfg, sb_cfg, dnt_cfg) = {
        let cfg = state.config.lock();
        (
            cfg.quality_changer.clone(),
            cfg.sponsorblock.clone(),
            cfg.do_not_track.clone(),
        )
    };

    // Resolve adaptive audio streams + SponsorBlock segments in parallel
    let (stream_res, segments) = tokio::join!(
        ytm::resolve_audio_streams(
            &state.http,
            &state.rustypipe,
            &track.video_id,
            &quality_cfg,
            is_logged_in
        ),
        sponsorblock::fetch_segments(&state.http, &track.video_id, &sb_cfg, &dnt_cfg, &state.dnt)
    );

    if !state.is_playback_generation_current(generation) {
        return Ok(state.player_state.lock().clone());
    }

    // Record blocked YouTube web telemetry pings for transparency (native client sends 0 telemetry!)
    if dnt_cfg.enabled {
        state.dnt.record_telemetry_blocked(3);
    }

    match stream_res {
        Ok((chosen, available)) => {
            {
                let mut ps = state.player_state.lock();
                if !state.is_playback_generation_current(generation) {
                    return Ok(ps.clone());
                }
                ps.active_stream = Some(chosen.info.clone());
                ps.available_streams = available;
                ps.sponsor_segments = segments.clone();
            }

            // Cache resolved streams for seamless mid-track quality switching
            let mut full_list = Vec::new();
            full_list.push(chosen.clone());
            *state.current_streams.lock() = full_list;

            state
                .audio
                .send(AudioCommand::SetSponsorSegments(segments));
            state.audio.send(AudioCommand::Load {
                stream: chosen,
                start_secs: 0.0,
                auto_play: true,
            });

            state.discord.update_track(
                track.clone(),
                true,
                0.0,
                track.duration_secs as f64,
            );

            // Auto-populate Up Next Radio in background if queue only has 1 track
            let needs_radio = state.player_state.lock().queue.len() <= 1;
            if needs_radio {
                let st = state.inner().clone();
                let app_h = app.clone();
                let vid = track.video_id.clone();
                tokio::spawn(async move {
                    let related = ytm::fetch_radio_up_next(&st.rustypipe, &vid).await;
                    if !related.is_empty() && st.is_playback_generation_current(generation) {
                        let mut ps = st.player_state.lock();
                        if st.is_playback_generation_current(generation)
                            && ps.current_track.as_ref().map(|t| t.video_id.as_str())
                                == Some(vid.as_str())
                            && ps.queue.len() <= 1
                        {
                            ps.queue.extend(related);
                            let snap = ps.clone();
                            drop(ps);
                            let _ = app_h.emit("player:state", snap);
                        }
                    }
                });
            }

            let snap = state.player_state.lock().clone();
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

#[tauri::command]
pub fn toggle_play_pause(
    app: AppHandle,
    state: State<'_, SharedAppState>,
) -> PlayerStateSnapshot {
    let (next_playing, track_opt, pos, dur) = {
        let mut ps = state.player_state.lock();
        ps.is_playing = !ps.is_playing;
        (
            ps.is_playing,
            ps.current_track.clone(),
            ps.position_secs,
            ps.duration_secs,
        )
    };

    state.audio.send(if next_playing {
        AudioCommand::Play
    } else {
        AudioCommand::Pause
    });
    state.update_smtc_playback(next_playing, pos);
    if let Some(track) = track_opt {
        state.discord.update_track(track, next_playing, pos, dur);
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
    let clamped = seconds.max(0.0);
    let (playing, track_opt, dur) = {
        let mut ps = state.player_state.lock();
        ps.position_secs = clamped;
        (ps.is_playing, ps.current_track.clone(), ps.duration_secs)
    };
    state.audio.send(AudioCommand::Seek(clamped));
    state.update_smtc_playback(playing, clamped);
    if let Some(track) = track_opt {
        state.discord.update_track(track, playing, clamped, dur);
    }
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
    state.persist_config();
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
    state.persist_config();
    let _ = app.emit("volume:hud", next);
    let _ = app.emit("player:state", state.player_state.lock().clone());
    next
}

#[tauri::command]
pub fn undo_sponsor_skip(
    state: State<'_, SharedAppState>,
    uuid: String,
    from_secs: f64,
) {
    state.audio.send(AudioCommand::UndoSponsorSkip {
        uuid,
        seek_to_secs: from_secs,
    });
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

    let (generation, track_opt) = {
        let ps = state.player_state.lock();
        (
            state.current_playback_generation(),
            ps.current_track.clone(),
        )
    };

    if let Some(track) = track_opt {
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

        if !state.is_playback_generation_current(generation) {
            return Ok(state.player_state.lock().clone());
        }

        match stream_res {
            Ok((chosen, available)) => {
                let (live_pos, was_playing) = {
                    let mut ps = state.player_state.lock();
                    if !state.is_playback_generation_current(generation) {
                        return Ok(ps.clone());
                    }
                    ps.active_stream = Some(chosen.info.clone());
                    ps.available_streams = available;
                    (ps.position_secs, ps.is_playing)
                };
                state.audio.send(AudioCommand::Load {
                    stream: chosen,
                    start_secs: live_pos,
                    auto_play: was_playing,
                });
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
        if let Some(r) = repeat_mode {
            ps.repeat_mode = r;
        }
        if let Some(s) = shuffle {
            ps.shuffle = s;
        }
    }
    let snap = state.player_state.lock().clone();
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
