pub mod audio;
pub mod auth;
pub mod commands;
pub mod config;
mod deep_link;
mod media_protocol;
pub mod models;
pub mod net;
pub mod platform;
pub mod plugins;
pub mod state;
pub mod ytm;

pub use deep_link::parse_bragi_deep_link;

use crate::audio::cache::AudioCache;
use crate::audio::engine::{AudioEngineHandle, AudioEngineInit, AudioEvent};
use crate::auth::{AuthManager, SecureCacheStorage};
use crate::config::AppConfig;
use crate::models::{PlayerStateSnapshot, TrackItem};
use crate::plugins::discord::DiscordHandle;
use crate::plugins::do_not_track::DoNotTrackGuard;
use crate::plugins::lyrics::LyricsService;
use crate::state::{
    AppState, FetchCache, NextTrackPrefetchState, PlaybackGeneration, SharedAppState,
    apply_last_session, load_last_session,
};
use parking_lot::Mutex;
use rustypipe::client::RustyPipe;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use tauri::{Emitter, Manager};
use tauri_plugin_autostart::MacosLauncher;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let env_filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("bragi_lib=info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(env_filter)
        .try_init();

    tauri::Builder::default()
        .register_asynchronous_uri_scheme_protocol(
            "bragi-media",
            media_protocol::handle_bragi_media_protocol,
        )
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec!["--minimized"]),
        ))
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            platform::windows::show_or_recreate_main_window(app);
        }))
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            let app_data_dir = app
                .path()
                .app_data_dir()
                .unwrap_or_else(|_| std::env::temp_dir().join("bragi"));
            let _ = std::fs::create_dir_all(&app_data_dir);

            let config_path = app_data_dir.join("bragi-settings.json");
            let recent_path = app_data_dir.join("recent-tracks.json");
            let session_path = app_data_dir.join("last-session.json");
            let rp_cache_path = app_data_dir.join("rustypipe-cache.json");
            let webview_profile_dir = app_data_dir.join("ytm-auth-webview");

            let initial_config = AppConfig::load_from_file(&config_path);
            let local_recent: Vec<TrackItem> = std::fs::read_to_string(&recent_path)
                .ok()
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default();

            let http = reqwest::Client::builder()
                .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/133.0.0.0 Safari/537.36")
                .connect_timeout(std::time::Duration::from_secs(10))
                .timeout(std::time::Duration::from_secs(20))
                .redirect(net::build_safe_redirect_policy())
                .dns_resolver(Arc::new(net::PublicIpDnsResolver))
                .build()
                .expect("failed to build HTTP client");

            let rustypipe = RustyPipe::builder()
                .storage(Box::new(SecureCacheStorage::new(rp_cache_path.clone())))
                .no_reporter()
                .build()
                .expect("failed to initialize RustyPipe");

            let rt_handle = tauri::async_runtime::handle().inner().clone();
            let discord = DiscordHandle::spawn(initial_config.discord.clone());

            let app_handle_audio = app.handle().clone();
            let shared_state_cell: Arc<Mutex<Option<SharedAppState>>> = Arc::new(Mutex::new(None));
            let shared_state_cb = Arc::clone(&shared_state_cell);
            let playback_generation = PlaybackGeneration::new();

            let audio = AudioEngineHandle::spawn(
                AudioEngineInit {
                    http: http.clone(),
                    runtime: rt_handle.clone(),
                    initial_eq: initial_config.equalizer.clone(),
                    initial_volume: initial_config.precise_volume.saved_volume,
                    initial_exp: initial_config.precise_volume.exponential_curve,
                    initial_loudness_norm: initial_config.general.loudness_normalization,
                    initial_output_device: initial_config.general.audio_output_device.clone(),
                    latest_generation: playback_generation.shared(),
                },
                move |evt| {
                    let Some(st) = shared_state_cb.lock().clone() else {
                        return;
                    };
                    match evt {
                        AudioEvent::Position {
                            generation,
                            position_secs,
                            duration_secs,
                            is_playing,
                            is_buffering,
                        } => {
                            if !st.is_playback_generation_current(generation) {
                                return;
                            }
                            let Some((dur_final, prefetch_vid)) = ({
                                let mut ps = st.player_state.lock();
                                if !st.is_playback_generation_current(generation) {
                                    None
                                } else {
                                    ps.position_secs = position_secs;
                                    if duration_secs > 1.0 {
                                        ps.duration_secs = duration_secs;
                                    }
                                    ps.is_playing = is_playing;
                                    ps.is_buffering = is_buffering;
                                    let prefetch_vid = state::select_prefetch_candidate(
                                        &ps,
                                        position_secs,
                                        ps.duration_secs,
                                    );
                                    Some((ps.duration_secs, prefetch_vid))
                                }
                            }) else {
                                return;
                            };
                            // Skip 12 Hz WebView IPC ticks while hidden in System Tray to save CPU & RAM
                            if st.window_visible.load(Ordering::Relaxed) {
                                let _ = app_handle_audio.emit(
                                    "player:tick",
                                    serde_json::json!({
                                        "position_secs": position_secs,
                                        "duration_secs": dur_final,
                                        "is_playing": is_playing,
                                        "is_buffering": is_buffering
                                    }),
                                );
                            }
                            if let Some(next_vid) = prefetch_vid {
                                crate::commands::maybe_spawn_next_track_prefetch(
                                    &st, generation, next_vid,
                                );
                            }
                        }
                        AudioEvent::TrackEnded { generation } => {
                            if !st.is_playback_generation_current(generation) {
                                return;
                            }
                            let Some((snap, pos)) = ({
                                let mut ps = st.player_state.lock();
                                if !st.is_playback_generation_current(generation) {
                                    None
                                } else {
                                    ps.is_playing = false;
                                    ps.is_buffering = false;
                                    Some((ps.clone(), ps.position_secs))
                                }
                            }) else {
                                return;
                            };
                            st.update_smtc_playback(false, pos);
                            let _ = app_handle_audio.emit("player:state", snap);
                            let app_h = app_handle_audio.clone();
                            let st_next = st.clone();
                            tauri::async_runtime::spawn(async move {
                                if !st_next.is_playback_generation_current(generation) {
                                    return;
                                }
                                let _ = crate::commands::advance_playback_next(
                                    app_h,
                                    st_next,
                                    true,
                                    Some(generation),
                                )
                                .await;
                            });
                        }
                        AudioEvent::SponsorSkipped(skip_evt) => {
                            let new_pos = skip_evt.to_secs;
                            let matched = {
                                let mut ps = st.player_state.lock();
                                if ps.sponsor_segments.iter().any(|s| s.uuid == skip_evt.uuid) {
                                    if new_pos.is_finite() && new_pos >= 0.0 {
                                        ps.position_secs = new_pos;
                                    }
                                    Some((ps.current_track.clone(), ps.is_playing, ps.duration_secs))
                                } else {
                                    None
                                }
                            };
                            if let Some((track_opt, is_playing, dur)) = matched {
                                st.update_smtc_playback(is_playing, new_pos);
                                if let Some(track) = track_opt {
                                    st.discord.update_track(track, is_playing, new_pos, dur);
                                }
                                let _ = app_handle_audio.emit("sponsorblock:skipped", skip_evt);
                            }
                        }
                        AudioEvent::Error {
                            generation,
                            message,
                            recoverable_position_secs,
                        } => {
                            if generation != 0 && !st.is_playback_generation_current(generation) {
                                return;
                            }
                            if generation != 0
                                && let Some(resume_secs) = recoverable_position_secs
                            {
                                let recovery_dispatch = {
                                    let mut ps = st.player_state.lock();
                                    if !st.is_playback_generation_current(generation) {
                                        None
                                    } else {
                                        let is_cache = ps
                                            .active_stream
                                            .as_ref()
                                            .is_some_and(|s| s.source == "cache");
                                        if is_cache {
                                            None
                                        } else if let Some(track) = ps.current_track.clone() {
                                            let failed_source = ps
                                                .active_stream
                                                .as_ref()
                                                .map(|s| s.source.clone());
                                            let failed_codec = ps
                                                .active_stream
                                                .as_ref()
                                                .map(|s| s.codec.clone());
                                            let plan_opt = st.stream_recovery.lock().try_claim(
                                                &track.video_id,
                                                failed_source.as_deref(),
                                                failed_codec.as_deref(),
                                                std::time::Instant::now(),
                                            );
                                            if let Some(plan) = plan_opt
                                                && let Some(next_gen) = st
                                                    .advance_playback_generation_if_current(
                                                        generation,
                                                    )
                                            {
                                                let was_playing = ps.is_playing;
                                                let safe_resume = if resume_secs.is_finite() {
                                                    resume_secs.max(0.0)
                                                } else {
                                                    ps.position_secs.max(0.0)
                                                };
                                                ps.is_buffering = true;
                                                ps.error_message = None;
                                                ps.position_secs = safe_resume;
                                                Some((
                                                    ps.clone(),
                                                    crate::commands::StreamRecoveryRequest {
                                                        track,
                                                        resume_secs: safe_resume,
                                                        was_playing,
                                                        generation: next_gen,
                                                        original_error: message.clone(),
                                                        plan,
                                                    },
                                                ))
                                            } else {
                                                None
                                            }
                                        } else {
                                            None
                                        }
                                    }
                                };
                                if let Some((snap, req)) = recovery_dispatch {
                                    let _ = app_handle_audio.emit("player:state", snap);
                                    let app_h = app_handle_audio.clone();
                                    let st_rec = st.clone();
                                    tauri::async_runtime::spawn(async move {
                                        crate::commands::recover_interrupted_stream(
                                            app_h, st_rec, req,
                                        )
                                        .await;
                                    });
                                    return;
                                }
                            }
                            let Some((snap, pos, corrupt_vid)) = ({
                                let mut ps = st.player_state.lock();
                                if generation != 0 && !st.is_playback_generation_current(generation)
                                {
                                    None
                                } else {
                                    ps.is_buffering = false;
                                    ps.is_playing = false;
                                    ps.error_message = Some(message);
                                    let corrupt_vid = if ps
                                        .active_stream
                                        .as_ref()
                                        .is_some_and(|s| s.source == "cache")
                                    {
                                        ps.current_track.as_ref().map(|t| t.video_id.clone())
                                    } else {
                                        None
                                    };
                                    Some((ps.clone(), ps.position_secs, corrupt_vid))
                                }
                            }) else {
                                return;
                            };
                            if let Some(vid) = corrupt_vid {
                                st.audio_cache.remove(&vid);
                            }
                            if generation != 0 && st.is_playback_generation_current(generation) {
                                st.set_has_loaded_stream(false);
                            }
                            st.update_smtc_playback(false, pos);
                            if let Some(ref track) = snap.current_track {
                                st.discord.update_track(
                                    track.clone(),
                                    false,
                                    pos,
                                    snap.duration_secs,
                                );
                            }
                            let _ = app_handle_audio.emit("player:state", snap);
                        }
                    }
                },
            );

            let mut initial_player = PlayerStateSnapshot {
                volume_percent: initial_config.precise_volume.saved_volume,
                ..Default::default()
            };
            if initial_config.general.resume_last_session
                && let Some(last_session) = load_last_session(&session_path) {
                    apply_last_session(&mut initial_player, last_session);
                }
            let restored_track_meta = initial_player
                .current_track
                .clone()
                .map(|t| (t, initial_player.position_secs));

            let audio_cache = AudioCache::new(
                app_data_dir.join("audio-cache"),
                initial_config.audio_cache.max_bytes(),
            );
            audio_cache.set_enabled(initial_config.audio_cache.enabled);

            let state: SharedAppState = Arc::new(AppState {
                config: Mutex::new(initial_config.clone()),
                app_data_dir,
                config_path,
                recent_path,
                session_path,
                http,
                rustypipe,
                auth: AuthManager::new(rp_cache_path, webview_profile_dir),
                audio,
                audio_cache,
                lyrics: LyricsService::new(),
                discord,
                dnt: DoNotTrackGuard::new(),
                player_state: Mutex::new(initial_player),
                has_loaded_stream: AtomicBool::new(false),
                ambient_videos: Mutex::new(HashMap::new()),
                fetch_cache: Mutex::new(FetchCache::default()),
                local_recent: Mutex::new(local_recent),
                smtc: Mutex::new(None),
                playback_generation,
                radio_expand_lock: tokio::sync::Mutex::new(()),
                config_save_seq: Arc::new(AtomicU64::new(0)),
                quality_switch_seq: AtomicU64::new(0),
                sponsorblock_seq: AtomicU64::new(0),
                window_visible: AtomicBool::new(true),
                quitting: AtomicBool::new(false),
                window_parked_in_tray: AtomicBool::new(false),
                saved_window_geometry: Mutex::new(None),
                next_prefetch: Mutex::new(NextTrackPrefetchState::default()),
                stream_recovery: Mutex::new(state::StreamRecoveryBudget::default()),
                pending_deep_link: Mutex::new(None),
            });

            *shared_state_cell.lock() = Some(state.clone());
            app.manage(state.clone());

            // Initialize Windows SMTC & System Tray
            if let Some(smtc) = platform::windows::init_windows_smtc(app.handle(), state.clone()) {
                *state.smtc.lock() = Some(smtc);
                if let Some((track, pos)) = restored_track_meta {
                    state.update_smtc_metadata(&track);
                    state.update_smtc_playback(false, pos);
                }
            }
            let _ = platform::windows::init_system_tray(app.handle(), state.clone());

            // Register configured global precise-volume shortcuts
            commands::sync_global_volume_shortcuts(app.handle(), &state, &initial_config);

            let started_minimized = std::env::args().any(|a| a == "--minimized");
            // Wire Windows close-to-tray, minimize-to-tray, WebView2 low-memory hint, and crash self-healing
            if platform::windows::should_attach_main_lifecycle_on_startup(
                started_minimized,
                initial_config.general.unload_webview_in_tray,
            ) && let Some(win) = app.get_webview_window("main")
            {
                platform::windows::attach_main_window_lifecycle(
                    app.handle().clone(),
                    win,
                    state.clone(),
                );
            }
            if started_minimized {
                platform::windows::send_startup_window_to_tray(app.handle(), &state);
            }

            // Register `bragi://` deep-link scheme & wire cold-start + running-instance handling.
            deep_link::init_deep_links(app, &state);

            // Silently check cached Google OAuth session on startup & resolve real profile
            let state_auth = state.clone();
            let app_auth = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                if let Some(auth_state) = state_auth
                    .auth
                    .check_existing_session(&state_auth.http, &state_auth.rustypipe)
                    .await
                {
                    let _ = app_auth.emit("auth:state-changed", auth_state);
                }
            });

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_config,
            commands::get_builtin_eq_presets,
            commands::list_audio_output_devices,
            commands::update_config,
            commands::update_equalizer,
            commands::get_auth_state,
            commands::start_ytm_webview_login,
            commands::cancel_ytm_login,
            commands::login_with_cookie,
            commands::logout,
            commands::get_home_feed,
            commands::search_music,
            commands::get_collection_detail,
            commands::resolve_ambient_video,
            commands::get_library_data,
            commands::get_player_state,
            commands::play_track,
            commands::play_next_track,
            commands::play_previous_track,
            commands::load_more_radio,
            commands::enqueue_track,
            commands::remove_from_queue,
            commands::reorder_queue,
            commands::clear_upcoming_queue,
            commands::set_track_like,
            commands::toggle_play_pause,
            commands::seek_to,
            commands::set_volume,
            commands::step_precise_volume,
            commands::undo_sponsor_skip,
            commands::switch_audio_quality,
            commands::set_repeat_shuffle,
            commands::get_synced_lyrics,
            commands::get_privacy_stats,
            commands::get_audio_cache_stats,
            commands::clear_audio_cache,
            commands::take_pending_deep_link,
            commands::resolve_track_metadata,
            commands::check_for_update,
            commands::install_update,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Bragi")
        .run(|app_handle, event| {
            if let tauri::RunEvent::ExitRequested { code, api, .. } = event
                && code.is_none() {
                    let recovering = platform::windows::is_recovering_main_window();
                    let (quitting, unload_webview_in_tray, window_parked_in_tray) = app_handle
                        .try_state::<SharedAppState>()
                        .map(|st| {
                            (
                                st.quitting.load(Ordering::Acquire),
                                st.config.lock().general.unload_webview_in_tray,
                                st.window_parked_in_tray.load(Ordering::Acquire),
                            )
                        })
                        .unwrap_or((false, false, false));
                    if state::should_prevent_exit_on_window_close(
                        quitting,
                        recovering,
                        unload_webview_in_tray,
                        window_parked_in_tray,
                    ) {
                        api.prevent_exit();
                    }
                }
        });
}
