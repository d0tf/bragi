pub mod audio;
pub mod auth;
pub mod commands;
pub mod config;
pub mod models;
pub mod platform;
pub mod plugins;
pub mod state;
pub mod ytm;

use crate::audio::engine::{AudioEngineHandle, AudioEvent};
use crate::auth::{AuthManager, SecureCacheStorage};
use crate::config::AppConfig;
use crate::models::{PlayerStateSnapshot, TrackItem};
use crate::plugins::discord::DiscordHandle;
use crate::plugins::do_not_track::DoNotTrackGuard;
use crate::plugins::lyrics::LyricsService;
use crate::state::{AppState, PlaybackGeneration, SharedAppState};
use parking_lot::Mutex;
use rustypipe::client::RustyPipe;
use std::sync::Arc;
use tauri::{Emitter, Manager, WindowEvent};
use tauri_plugin_autostart::MacosLauncher;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter("bragi_lib=info")
        .try_init();

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec!["--minimized"]),
        ))
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.show();
                let _ = win.unminimize();
                let _ = win.set_focus();
            }
        }))
        .setup(|app| {
            let app_data_dir = app
                .path()
                .app_data_dir()
                .unwrap_or_else(|_| std::env::temp_dir().join("bragi"));
            let _ = std::fs::create_dir_all(&app_data_dir);

            let config_path = app_data_dir.join("bragi-settings.json");
            let recent_path = app_data_dir.join("recent-tracks.json");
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

            let audio = AudioEngineHandle::spawn(
                http.clone(),
                rt_handle.clone(),
                initial_config.equalizer.clone(),
                initial_config.precise_volume.saved_volume,
                initial_config.precise_volume.exponential_curve,
                move |evt| {
                    let Some(st) = shared_state_cb.lock().clone() else {
                        return;
                    };
                    match evt {
                        AudioEvent::Position {
                            position_secs,
                            duration_secs,
                            is_playing,
                            is_buffering,
                        } => {
                            let dur_final = {
                                let mut ps = st.player_state.lock();
                                ps.position_secs = position_secs;
                                if duration_secs > 1.0 {
                                    ps.duration_secs = duration_secs;
                                }
                                ps.is_playing = is_playing;
                                ps.is_buffering = is_buffering;
                                ps.duration_secs
                            };
                            // Skip 12 Hz WebView IPC ticks while hidden in System Tray to save CPU & RAM
                            let is_visible = app_handle_audio
                                .get_webview_window("main")
                                .and_then(|w| w.is_visible().ok())
                                .unwrap_or(true);
                            if is_visible {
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
                        }
                        AudioEvent::TrackEnded => {
                            let (snap, pos) = {
                                let mut ps = st.player_state.lock();
                                ps.is_playing = false;
                                ps.is_buffering = false;
                                (ps.clone(), ps.position_secs)
                            };
                            st.update_smtc_playback(false, pos);
                            let _ = app_handle_audio.emit("player:state", snap);
                            let _ = app_handle_audio.emit("player:ended", ());
                        }
                        AudioEvent::SponsorSkipped(skip_evt) => {
                            let _ = app_handle_audio.emit("sponsorblock:skipped", skip_evt);
                        }
                        AudioEvent::Error(msg) => {
                            let (snap, pos) = {
                                let mut ps = st.player_state.lock();
                                ps.is_buffering = false;
                                ps.is_playing = false;
                                ps.error_message = Some(msg);
                                (ps.clone(), ps.position_secs)
                            };
                            st.update_smtc_playback(false, pos);
                            let _ = app_handle_audio.emit("player:state", snap);
                        }
                    }
                },
            );

            let mut initial_player = PlayerStateSnapshot::default();
            initial_player.volume_percent = initial_config.precise_volume.saved_volume;

            let state: SharedAppState = Arc::new(AppState {
                config: Mutex::new(initial_config.clone()),
                app_data_dir,
                config_path,
                recent_path,
                http,
                rustypipe,
                auth: AuthManager::new(rp_cache_path, webview_profile_dir),
                audio,
                lyrics: LyricsService::new(),
                discord,
                dnt: DoNotTrackGuard::new(),
                player_state: Mutex::new(initial_player),
                current_streams: Mutex::new(Vec::new()),
                local_recent: Mutex::new(local_recent),
                smtc: Mutex::new(None),
                playback_generation: PlaybackGeneration::new(),
            });

            *shared_state_cell.lock() = Some(state.clone());

            // Initialize Windows SMTC & System Tray
            if let Some(smtc) = platform::windows::init_windows_smtc(app.handle(), state.clone()) {
                *state.smtc.lock() = Some(smtc);
            }
            let _ = platform::windows::init_system_tray(app.handle(), state.clone());

            // Register configured global precise-volume shortcuts
            commands::sync_global_volume_shortcuts(app.handle(), &state, &initial_config);

            // Wire Windows close-to-tray & minimize-to-tray behavior
            if let Some(win) = app.get_webview_window("main") {
                let state_win = state.clone();
                let win_clone = win.clone();
                win.on_window_event(move |event| match event {
                    WindowEvent::CloseRequested { api, .. } => {
                        let close_to_tray = state_win.config.lock().general.close_to_tray;
                        if close_to_tray {
                            api.prevent_close();
                            let _ = win_clone.hide();
                        } else {
                            state_win.discord.clear();
                        }
                    }
                    WindowEvent::Resized(_) => {
                        let min_to_tray = state_win.config.lock().general.minimize_to_tray;
                        if min_to_tray && win_clone.is_minimized().unwrap_or(false) {
                            let _ = win_clone.hide();
                        }
                    }
                    _ => {}
                });
            }

            // Silently check cached Google OAuth session on startup & resolve real profile
            let state_auth = state.clone();
            let app_auth = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let auth_state = state_auth
                    .auth
                    .check_existing_session(&state_auth.http, &state_auth.rustypipe)
                    .await;
                let _ = app_auth.emit("auth:state-changed", auth_state);
            });

            app.manage(state);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_config,
            commands::get_builtin_eq_presets,
            commands::update_config,
            commands::update_equalizer,
            commands::get_auth_state,
            commands::start_ytm_webview_login,
            commands::cancel_ytm_login,
            commands::login_with_cookie,
            commands::start_browser_login,
            commands::poll_browser_login,
            commands::cancel_browser_login,
            commands::logout,
            commands::get_home_feed,
            commands::search_music,
            commands::get_collection_detail,
            commands::get_library_data,
            commands::get_player_state,
            commands::play_track,
            commands::load_more_radio,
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
            commands::sanitize_share_url,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Bragi");
}
