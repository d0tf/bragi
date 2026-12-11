pub mod audio;
pub mod auth;
pub mod commands;
pub mod config;
pub mod models;
pub mod platform;
pub mod plugins;
pub mod state;
pub mod ytm;

use crate::audio::cache::AudioCache;
use crate::audio::engine::{AudioEngineHandle, AudioEvent};
use crate::auth::{AuthManager, SecureCacheStorage};
use crate::config::AppConfig;
use crate::models::{DeepLinkTarget, PlayerStateSnapshot, TrackItem};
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
use tauri_plugin_deep_link::DeepLinkExt;

const MAX_DEEP_LINK_LEN: usize = 2048;
const MAX_DEEP_LINK_QUERY_PAIRS: usize = 64;

/// Parse and strictly validate a `bragi://play?...` deep-link URI matching `landing-page/js/listen.js`.
/// Accepted query keys (priority order, first present key decides): `v`, `list`, `browse`, `channel`.
/// Rejects any other scheme, host, or invalid YouTube ID and ignores all extra tracking parameters.
pub fn parse_bragi_deep_link(raw: &str) -> Option<DeepLinkTarget> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_DEEP_LINK_LEN {
        return None;
    }

    let parsed = url::Url::parse(trimmed).ok()?;
    if !parsed.scheme().eq_ignore_ascii_case("bragi") {
        return None;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() || parsed.port().is_some() {
        return None;
    }

    let host_ok = parsed
        .host_str()
        .is_some_and(|h| h.eq_ignore_ascii_case("play"))
        && (parsed.path().is_empty() || parsed.path() == "/");
    let path_ok =
        parsed.host_str().is_none() && parsed.path().trim_matches('/').eq_ignore_ascii_case("play");
    if !host_ok && !path_ok {
        return None;
    }

    let mut v_slot: Option<String> = None;
    let mut list_slot: Option<String> = None;
    let mut browse_slot: Option<String> = None;
    let mut channel_slot: Option<String> = None;

    for (k, v) in parsed.query_pairs().take(MAX_DEEP_LINK_QUERY_PAIRS) {
        match k.as_ref() {
            "v" if v_slot.is_none() => v_slot = Some(v.into_owned()),
            "list" if list_slot.is_none() => list_slot = Some(v.into_owned()),
            "browse" if browse_slot.is_none() => browse_slot = Some(v.into_owned()),
            "channel" if channel_slot.is_none() => channel_slot = Some(v.into_owned()),
            _ => {}
        }
    }

    for (key, raw_val) in [
        ("v", v_slot),
        ("list", list_slot),
        ("browse", browse_slot),
        ("channel", channel_slot),
    ] {
        let Some(raw_val) = raw_val else {
            continue;
        };
        let id = raw_val.trim();
        if !ytm::is_valid_youtube_id(id) {
            return None;
        }
        return match key {
            "v" => Some(DeepLinkTarget {
                kind: "track".into(),
                id: id.to_string(),
            }),
            "list" => {
                if id.starts_with("OLAK5uy_") {
                    Some(DeepLinkTarget {
                        kind: "album".into(),
                        id: id.to_string(),
                    })
                } else {
                    let clean_id = id
                        .strip_prefix("VL")
                        .filter(|rest| !rest.is_empty())
                        .unwrap_or(id);
                    Some(DeepLinkTarget {
                        kind: "playlist".into(),
                        id: clean_id.to_string(),
                    })
                }
            }
            "browse" => Some(DeepLinkTarget {
                kind: "album".into(),
                id: id.to_string(),
            }),
            "channel" => Some(DeepLinkTarget {
                kind: "artist".into(),
                id: id.to_string(),
            }),
            _ => None,
        };
    }

    None
}

fn dispatch_deep_link_target(app: &tauri::AppHandle, target: DeepLinkTarget) {
    if let Some(state) = app.try_state::<SharedAppState>() {
        *state.pending_deep_link.lock() = Some(target);
    }
    platform::windows::show_or_recreate_main_window(app);
    let _ = app.emit("bragi:deep-link", ());
}

fn parse_byte_range(header: Option<&str>, total_len: u64) -> (u64, u64) {
    const MAX_CHUNK: u64 = 2_097_152; // 2 MiB per HTTP range slice (fewer upstream round-trips)
    let has_total = total_len > 0;
    let last_byte = total_len.saturating_sub(1);
    let default_end = if has_total {
        (MAX_CHUNK - 1).min(last_byte)
    } else {
        MAX_CHUNK - 1
    };

    let Some(raw) = header.and_then(|s| s.trim().strip_prefix("bytes=")) else {
        return (0, default_end);
    };
    let first_range = raw.split(',').next().unwrap_or("").trim();
    let Some((start_str, end_str)) = first_range.split_once('-') else {
        return (0, default_end);
    };
    let parsed_start = start_str.trim().parse::<u64>().unwrap_or(0);
    let start = if has_total {
        parsed_start.min(last_byte)
    } else {
        parsed_start
    };
    let requested_end = end_str
        .trim()
        .parse::<u64>()
        .ok()
        .unwrap_or_else(|| start.saturating_add(MAX_CHUNK - 1));
    let mut capped_end = requested_end.min(start.saturating_add(MAX_CHUNK - 1));
    if has_total {
        capped_end = capped_end.min(last_byte);
    }
    (start, capped_end.max(start))
}

fn empty_media_response(status: u16) -> tauri::http::Response<Vec<u8>> {
    tauri::http::Response::builder()
        .status(status)
        .body(Vec::new())
        .unwrap_or_else(|_| tauri::http::Response::new(Vec::new()))
}

fn validate_media_protocol_request(
    webview_label: &str,
    method: &tauri::http::Method,
) -> Result<(), u16> {
    if webview_label != "main" {
        return Err(403);
    }
    if method != tauri::http::Method::GET {
        return Err(405);
    }
    Ok(())
}

async fn read_media_response_body(
    upstream: &mut reqwest::Response,
    upstream_status: u16,
    max_chunk_len: usize,
) -> Result<Vec<u8>, &'static str> {
    if upstream_status == 206
        && upstream
            .content_length()
            .is_some_and(|len| len > max_chunk_len as u64)
    {
        return Err("upstream 206 body exceeded requested chunk length");
    }

    let initial_cap = upstream
        .content_length()
        .map(|len| (len as usize).min(max_chunk_len))
        .unwrap_or_else(|| max_chunk_len.min(64 * 1024));
    let mut buf = Vec::with_capacity(initial_cap);

    if upstream_status == 200 {
        while buf.len() < max_chunk_len {
            match upstream.chunk().await {
                Ok(Some(chunk)) => {
                    let remaining = max_chunk_len - buf.len();
                    let take = chunk.len().min(remaining);
                    buf.extend_from_slice(&chunk[..take]);
                }
                Ok(None) => break,
                Err(_) => return Err("upstream 200 read failed"),
            }
        }
        Ok(buf)
    } else {
        loop {
            match upstream.chunk().await {
                Ok(Some(chunk)) => {
                    if buf.len().saturating_add(chunk.len()) > max_chunk_len {
                        return Err("upstream 206 body exceeded requested chunk length");
                    }
                    buf.extend_from_slice(&chunk);
                }
                Ok(None) => break,
                Err(_) => return Err("upstream 206 read failed"),
            }
        }
        Ok(buf)
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter("bragi_lib=info")
        .try_init();

    tauri::Builder::default()
        .register_asynchronous_uri_scheme_protocol("bragi-media", |ctx, request, responder| {
            if let Err(status) =
                validate_media_protocol_request(ctx.webview_label(), request.method())
            {
                responder.respond(empty_media_response(status));
                return;
            }
            let app = ctx.app_handle().clone();
            tauri::async_runtime::spawn(async move {
                const MAX_FULL_200_BODY: u64 = 32 * 1024 * 1024;
                let path = request.uri().path();
                let key = path
                    .trim_start_matches("/video/")
                    .trim_start_matches('/')
                    .to_string();

                let Some(state) = app.try_state::<SharedAppState>() else {
                    responder.respond(empty_media_response(503));
                    return;
                };

                if !ytm::is_valid_youtube_id(&key) {
                    responder.respond(empty_media_response(400));
                    return;
                }

                let Some(stream) = state.get_ambient_video(&key) else {
                    responder.respond(empty_media_response(404));
                    return;
                };

                let range_hdr = request
                    .headers()
                    .get("range")
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_string);

                let (start, end) = parse_byte_range(range_hdr.as_deref(), stream.content_length);

                let mut req = state
                    .http
                    .get(&stream.url)
                    .header(reqwest::header::RANGE, format!("bytes={start}-{end}"))
                    .header(reqwest::header::ACCEPT_ENCODING, "identity")
                    .timeout(std::time::Duration::from_secs(10));
                if let Some(ref ua) = stream.user_agent {
                    req = req.header(reqwest::header::USER_AGENT, ua.as_str());
                }

                match req.send().await {
                    Ok(mut upstream) => {
                        let upstream_status = upstream.status().as_u16();
                        if upstream_status == 403 || upstream_status == 410 {
                            state.remove_ambient_video(&key);
                        }
                        let allowed = upstream_status == 206 || (start == 0 && upstream_status == 200);
                        if !allowed {
                            responder.respond(empty_media_response(502));
                            return;
                        }
                        if upstream_status == 200
                            && upstream
                                .content_length()
                                .is_some_and(|len| len > MAX_FULL_200_BODY)
                        {
                            responder.respond(empty_media_response(502));
                            return;
                        }

                        let upstream_content_len = upstream.content_length();
                        let upstream_cr = if upstream_status == 206 {
                            upstream
                                .headers()
                                .get(reqwest::header::CONTENT_RANGE)
                                .and_then(|v| v.to_str().ok())
                                .map(str::to_string)
                        } else {
                            None
                        };

                        let max_chunk_len = (end.saturating_sub(start).saturating_add(1)) as usize;
                        let body_res =
                            read_media_response_body(&mut upstream, upstream_status, max_chunk_len)
                                .await;

                        match body_res {
                            Ok(bytes) => {
                                let len = bytes.len();
                                let actual_end = start.saturating_add(len.saturating_sub(1) as u64);
                                let total_len = if stream.content_length > 0 {
                                    stream.content_length
                                } else if upstream_status == 200 {
                                    upstream_content_len.unwrap_or(0)
                                } else {
                                    0
                                };
                                let content_range = upstream_cr.unwrap_or_else(|| {
                                    if total_len > 0 {
                                        format!("bytes {start}-{actual_end}/{total_len}")
                                    } else {
                                        format!("bytes {start}-{actual_end}/*")
                                    }
                                });
                                let resp = tauri::http::Response::builder()
                                    .status(206)
                                    .header("Content-Type", stream.mime_type.as_str())
                                    .header("Accept-Ranges", "bytes")
                                    .header("Cache-Control", "private, max-age=300")
                                    .header("Content-Range", content_range)
                                    .header("Content-Length", len.to_string())
                                    .body(bytes)
                                    .unwrap_or_else(|_| empty_media_response(502));
                                responder.respond(resp);
                            }
                            Err(_) => {
                                responder.respond(empty_media_response(502));
                            }
                        }
                    }
                    Err(_) => {
                        responder.respond(empty_media_response(502));
                    }
                }
            });
        })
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
                .redirect(ytm::build_safe_redirect_policy())
                .dns_resolver(Arc::new(plugins::sponsorblock::PublicIpDnsResolver))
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
                http.clone(),
                rt_handle.clone(),
                initial_config.equalizer.clone(),
                initial_config.precise_volume.saved_volume,
                initial_config.precise_volume.exponential_curve,
                initial_config.general.loudness_normalization,
                initial_config.general.audio_output_device.clone(),
                playback_generation.shared(),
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
                        } => {
                            if generation != 0 && !st.is_playback_generation_current(generation) {
                                return;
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
                                st.current_streams.lock().clear();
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
            if initial_config.general.resume_last_session {
                if let Some(last_session) = load_last_session(&session_path) {
                    apply_last_session(&mut initial_player, last_session);
                }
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
                current_streams: Mutex::new(Vec::new()),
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
            #[cfg(desktop)]
            {
                if let Err(err) = app.deep_link().register_all() {
                    tracing::warn!("Could not register bragi:// deep-link scheme at runtime: {err}");
                }

                let initial_target = app
                    .deep_link()
                    .get_current()
                    .ok()
                    .flatten()
                    .and_then(|urls| {
                        urls.into_iter()
                            .find_map(|u| parse_bragi_deep_link(u.as_str()))
                    })
                    .or_else(|| {
                        std::env::args()
                            .skip(1)
                            .find_map(|arg| parse_bragi_deep_link(&arg))
                    });
                if let Some(target) = initial_target {
                    *state.pending_deep_link.lock() = Some(target);
                }

                let app_deep_link = app.handle().clone();
                app.deep_link().on_open_url(move |event| {
                    if let Some(target) = event
                        .urls()
                        .into_iter()
                        .find_map(|u| parse_bragi_deep_link(u.as_str()))
                    {
                        dispatch_deep_link_target(&app_deep_link, target);
                    }
                });
            }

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
            commands::start_browser_login,
            commands::poll_browser_login,
            commands::cancel_browser_login,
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
            commands::sanitize_share_url,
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
            if let tauri::RunEvent::ExitRequested { code, api, .. } = event {
                if code.is_none() {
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
            }
        });
}

#[cfg(test)]
mod tests {
    use super::{
        empty_media_response, parse_byte_range, read_media_response_body,
        validate_media_protocol_request,
    };
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn parse_byte_range_respects_open_ranges_and_unknown_total_length() {
        assert_eq!(
            parse_byte_range(Some("bytes=0-"), 10_000_000),
            (0, 2_097_151)
        );
        assert_eq!(
            parse_byte_range(Some("bytes=1048576-2097151"), 10_000_000),
            (1_048_576, 2_097_151)
        );
        assert_eq!(
            parse_byte_range(Some("bytes=3000000-3004095"), 10_000_000),
            (3_000_000, 3_004_095)
        );
        assert_eq!(
            parse_byte_range(Some("bytes=9500000-"), 10_000_000),
            (9_500_000, 9_999_999)
        );
        // When content_length is 0 (unknown), seeking to an arbitrary start offset must still be preserved
        assert_eq!(
            parse_byte_range(Some("bytes=4500000-"), 0),
            (4_500_000, 6_597_151)
        );
        assert_eq!(parse_byte_range(None, 10_000_000), (0, 2_097_151));
        assert_eq!(parse_byte_range(None, 0), (0, 2_097_151));
    }

    #[test]
    fn empty_media_response_builds_without_panicking() {
        let not_found = empty_media_response(404);
        assert_eq!(not_found.status().as_u16(), 404);
        assert!(not_found.body().is_empty());

        let bad_gateway = empty_media_response(502);
        assert_eq!(bad_gateway.status().as_u16(), 502);
        assert!(bad_gateway.body().is_empty());
    }

    #[tokio::test]
    async fn read_media_response_body_accepts_bounded_206_and_rejects_oversized_206() {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback listener");
        let addr = listener.local_addr().expect("local addr");

        let server = tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut req_buf = [0u8; 1024];
                    let n = socket.read(&mut req_buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&req_buf[..n]);
                    let first_line = req.lines().next().unwrap_or("");

                    if first_line.contains("/chunked") {
                        let header = "HTTP/1.1 206 Partial Content\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
                        let chunk = vec![0xCDu8; 64];
                        let _ = socket.write_all(header.as_bytes()).await;
                        let _ = socket.write_all(b"40\r\n").await;
                        let _ = socket.write_all(&chunk).await;
                        let _ = socket.write_all(b"\r\n40\r\n").await;
                        let _ = socket.write_all(&chunk).await;
                        let _ = socket.write_all(b"\r\n0\r\n\r\n").await;
                    } else {
                        let body = vec![0xABu8; 128];
                        let header = format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-127/256\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = socket.write_all(header.as_bytes()).await;
                        let _ = socket.write_all(&body).await;
                    }
                    let _ = socket.shutdown().await;
                });
            }
        });

        let client = reqwest::Client::builder()
            .no_proxy()
            .build()
            .expect("build reqwest client");

        // 1. Content-Length 128 within 128-byte cap -> Ok
        let mut resp = client
            .get(format!("http://{addr}/with-cl"))
            .send()
            .await
            .expect("send /with-cl");
        assert_eq!(resp.status().as_u16(), 206);
        assert_eq!(resp.content_length(), Some(128));
        let body = read_media_response_body(&mut resp, 206, 128)
            .await
            .expect("bounded 206 with Content-Length should succeed");
        assert_eq!(body, vec![0xABu8; 128]);

        // 2. Content-Length 128 exceeding 64-byte cap -> Err (fast-fail)
        let mut resp = client
            .get(format!("http://{addr}/with-cl"))
            .send()
            .await
            .expect("send /with-cl oversized");
        assert_eq!(resp.status().as_u16(), 206);
        let err = read_media_response_body(&mut resp, 206, 64)
            .await
            .expect_err("oversized 206 with Content-Length should fail");
        assert!(err.contains("exceeded"), "unexpected error: {err}");

        // 3. Chunked (unknown length) 128 bytes within 128-byte cap -> Ok
        let mut resp = client
            .get(format!("http://{addr}/chunked"))
            .send()
            .await
            .expect("send /chunked");
        assert_eq!(resp.status().as_u16(), 206);
        assert_eq!(resp.content_length(), None);
        let body = read_media_response_body(&mut resp, 206, 128)
            .await
            .expect("bounded chunked 206 should succeed");
        assert_eq!(body, vec![0xCDu8; 128]);

        // 4. Chunked (unknown length) 128 bytes exceeding 64-byte cap -> Err (streaming check)
        let mut resp = client
            .get(format!("http://{addr}/chunked"))
            .send()
            .await
            .expect("send /chunked oversized");
        assert_eq!(resp.status().as_u16(), 206);
        assert_eq!(resp.content_length(), None);
        let err = read_media_response_body(&mut resp, 206, 64)
            .await
            .expect_err("oversized chunked 206 should fail");
        assert!(err.contains("exceeded"), "unexpected error: {err}");

        server.abort();
    }

    #[test]
    fn parse_bragi_deep_link_validates_all_listen_targets_and_rejects_malformed_uris() {
        use super::{DeepLinkTarget, parse_bragi_deep_link};

        assert_eq!(
            parse_bragi_deep_link("bragi://play?v=HBuKgYt4aeM&si=tracker&utm_source=x"),
            Some(DeepLinkTarget {
                kind: "track".into(),
                id: "HBuKgYt4aeM".into(),
            })
        );
        assert_eq!(
            parse_bragi_deep_link("bragi://play?list=VLPLabc123_XYZ"),
            Some(DeepLinkTarget {
                kind: "playlist".into(),
                id: "PLabc123_XYZ".into(),
            })
        );
        assert_eq!(
            parse_bragi_deep_link("bragi://play?list=OLAK5uy_n8cQcZ6OIsB"),
            Some(DeepLinkTarget {
                kind: "album".into(),
                id: "OLAK5uy_n8cQcZ6OIsB".into(),
            })
        );
        assert_eq!(
            parse_bragi_deep_link("bragi://play?browse=MPREb_n8cQcZ6OIsB"),
            Some(DeepLinkTarget {
                kind: "album".into(),
                id: "MPREb_n8cQcZ6OIsB".into(),
            })
        );
        assert_eq!(
            parse_bragi_deep_link("bragi://play?channel=UCC_OGcKdYY-aWFvVMFVGbzw"),
            Some(DeepLinkTarget {
                kind: "artist".into(),
                id: "UCC_OGcKdYY-aWFvVMFVGbzw".into(),
            })
        );

        // Priority key present with invalid ID must fail rather than falling through
        assert_eq!(
            parse_bragi_deep_link("bragi://play?v=../evil&list=PLabc123"),
            None
        );

        // Disallowed schemes, hosts, and empty/malformed IDs
        let rejected = [
            "https://bragi.teamtom.club/listen?v=HBuKgYt4aeM",
            "javascript:alert(1)",
            "bragi://settings?v=HBuKgYt4aeM",
            "bragi://play",
            "bragi://play?v=",
            "bragi://play?v=bad/id",
            "bragi://play?unknown=HBuKgYt4aeM",
            "bragi://user:pass@play?v=HBuKgYt4aeM",
            "bragi://play:8080?v=HBuKgYt4aeM",
            "bragi://play/extra?v=HBuKgYt4aeM",
        ];
        for raw in rejected {
            assert_eq!(
                parse_bragi_deep_link(raw),
                None,
                "expected deep link to be rejected: {raw}"
            );
        }

        // Valid trailing slash and hostless variants
        assert_eq!(
            parse_bragi_deep_link("bragi://play/?v=HBuKgYt4aeM"),
            Some(DeepLinkTarget {
                kind: "track".into(),
                id: "HBuKgYt4aeM".into(),
            })
        );
        assert_eq!(
            parse_bragi_deep_link("bragi:play?v=HBuKgYt4aeM"),
            Some(DeepLinkTarget {
                kind: "track".into(),
                id: "HBuKgYt4aeM".into(),
            })
        );

        // Rejects URIs exceeding MAX_DEEP_LINK_LEN (2048 bytes)
        let padding = "a".repeat(2040);
        let too_long = format!("bragi://play?v=HBuKgYt4aeM&pad={padding}");
        assert!(too_long.len() > super::MAX_DEEP_LINK_LEN);
        assert_eq!(parse_bragi_deep_link(&too_long), None);

        // Ignores query keys beyond MAX_DEEP_LINK_QUERY_PAIRS (64)
        let mut many_pairs = String::from("bragi://play?");
        for i in 0..64 {
            if i > 0 {
                many_pairs.push('&');
            }
            many_pairs.push_str(&format!("k{i}=1"));
        }
        many_pairs.push_str("&v=HBuKgYt4aeM");
        assert_eq!(parse_bragi_deep_link(&many_pairs), None);
    }

    #[test]
    fn validate_media_protocol_request_allows_only_main_webview_get() {
        use tauri::http::Method;

        assert_eq!(
            validate_media_protocol_request("main", &Method::GET),
            Ok(())
        );
        assert_eq!(
            validate_media_protocol_request("ytm-login", &Method::GET),
            Err(403)
        );
        assert_eq!(
            validate_media_protocol_request("other", &Method::GET),
            Err(403)
        );
        assert_eq!(
            validate_media_protocol_request("main", &Method::POST),
            Err(405)
        );
        assert_eq!(
            validate_media_protocol_request("main", &Method::HEAD),
            Err(405)
        );
        assert_eq!(
            validate_media_protocol_request("main", &Method::OPTIONS),
            Err(405)
        );
    }
}
