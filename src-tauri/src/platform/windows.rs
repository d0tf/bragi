use crate::audio::engine::AudioCommand;
use crate::state::SharedAppState;
use souvlaki::{MediaControlEvent, MediaControls, PlatformConfig, SeekDirection};
use std::sync::atomic::Ordering;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager};

fn apply_smtc_set_position(ps: &mut crate::models::PlayerStateSnapshot, secs: f64) -> f64 {
    let clamped = if secs.is_finite() {
        secs.clamp(0.0, ps.duration_secs.max(0.0))
    } else {
        0.0
    };
    ps.position_secs = clamped;
    clamped
}

fn apply_smtc_seek_delta(ps: &mut crate::models::PlayerStateSnapshot, delta_secs: f64) -> f64 {
    let next = if delta_secs.is_finite() {
        ps.position_secs + delta_secs
    } else {
        ps.position_secs
    };
    apply_smtc_set_position(ps, next)
}

fn sync_smtc_and_discord(state: &SharedAppState, is_playing: bool, position_secs: f64) {
    state.update_smtc_playback(is_playing, position_secs);
    let (track_opt, dur) = {
        let ps = state.player_state.lock();
        (ps.current_track.clone(), ps.duration_secs)
    };
    if let Some(track) = track_opt {
        state
            .discord
            .update_track(track, is_playing, position_secs, dur);
    }
}

/// Attach Windows System Media Transport Controls (SMTC) so hardware media keys
/// and the Windows 10/11 volume flyout display track art and control Bragi.
pub fn init_windows_smtc(app: &AppHandle, state: SharedAppState) -> Option<MediaControls> {
    let main_win = app.get_webview_window("main")?;
    #[cfg(target_os = "windows")]
    let hwnd = main_win.hwnd().ok().map(|h| h.0);
    #[cfg(not(target_os = "windows"))]
    let hwnd: Option<*mut std::ffi::c_void> = None;

    let config = PlatformConfig {
        display_name: "Bragi",
        dbus_name: "com.bragi.desktop",
        hwnd,
    };

    let mut controls = match MediaControls::new(config) {
        Ok(c) => c,
        Err(err) => {
            tracing::warn!("Failed to initialize Windows SMTC: {err}");
            return None;
        }
    };
    let app_handle = app.clone();

    if let Err(err) = controls.attach(move |event: MediaControlEvent| match event {
        MediaControlEvent::Play => {
            let needs_cold_load = state.current_streams.lock().is_empty();
            let (has_track, snap, pos) = {
                let mut ps = state.player_state.lock();
                if ps.current_track.is_none() {
                    return;
                }
                ps.is_playing = true;
                if needs_cold_load {
                    ps.is_buffering = true;
                }
                (true, ps.clone(), ps.position_secs)
            };
            if has_track && needs_cold_load {
                let app_h = app_handle.clone();
                let st = state.clone();
                tauri::async_runtime::spawn(async move {
                    crate::commands::resume_restored_track(app_h, st).await;
                });
            } else {
                state.audio.send(AudioCommand::Play);
                sync_smtc_and_discord(&state, true, pos);
            }
            let _ = app_handle.emit("player:state", snap);
        }
        MediaControlEvent::Pause => {
            let (snap, pos) = {
                let mut ps = state.player_state.lock();
                if crate::commands::apply_pause_state(&mut ps) {
                    let _ = state.next_playback_generation();
                }
                (ps.clone(), ps.position_secs)
            };
            state.audio.send(AudioCommand::Pause);
            sync_smtc_and_discord(&state, false, pos);
            state.persist_session();
            let _ = app_handle.emit("player:state", snap);
        }
        MediaControlEvent::Toggle => {
            let needs_cold_load = state.current_streams.lock().is_empty();
            let (transition, snap) = {
                let mut ps = state.player_state.lock();
                let Some(transition) =
                    crate::commands::apply_toggle_play_pause_state(&mut ps, needs_cold_load)
                else {
                    return;
                };
                if !transition.next_playing && transition.cancelled_buffering {
                    let _ = state.next_playback_generation();
                }
                (transition, ps.clone())
            };
            if transition.next_playing && needs_cold_load {
                let app_h = app_handle.clone();
                let st = state.clone();
                tauri::async_runtime::spawn(async move {
                    crate::commands::resume_restored_track(app_h, st).await;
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
            let _ = app_handle.emit("player:state", snap);
        }
        MediaControlEvent::Next => {
            let _ = app_handle.emit("player:media-key", "next");
        }
        MediaControlEvent::Previous => {
            let _ = app_handle.emit("player:media-key", "previous");
        }
        MediaControlEvent::Stop => {
            let _ = state.next_playback_generation();
            state.current_streams.lock().clear();
            let snap = {
                let mut ps = state.player_state.lock();
                crate::commands::apply_stop_state(&mut ps);
                ps.clone()
            };
            state.audio.send(AudioCommand::Stop);
            state.update_smtc_stopped();
            state.discord.clear();
            state.persist_session();
            let _ = app_handle.emit("player:state", snap);
        }
        MediaControlEvent::SetPosition(pos) => {
            let has_loaded_stream = !state.current_streams.lock().is_empty();
            let (clamped, is_playing, snap) = {
                let mut ps = state.player_state.lock();
                let secs = apply_smtc_set_position(&mut ps, pos.0.as_secs_f64());
                (secs, ps.is_playing, ps.clone())
            };
            if has_loaded_stream {
                state.audio.send(AudioCommand::Seek(clamped));
            }
            sync_smtc_and_discord(&state, is_playing, clamped);
            state.persist_session();
            let _ = app_handle.emit("player:state", snap);
        }
        MediaControlEvent::Seek(dir) => {
            let has_loaded_stream = !state.current_streams.lock().is_empty();
            let delta = match dir {
                SeekDirection::Forward => 10.0,
                SeekDirection::Backward => -10.0,
            };
            let (clamped, is_playing, snap) = {
                let mut ps = state.player_state.lock();
                let secs = apply_smtc_seek_delta(&mut ps, delta);
                (secs, ps.is_playing, ps.clone())
            };
            if has_loaded_stream {
                state.audio.send(AudioCommand::Seek(clamped));
            }
            sync_smtc_and_discord(&state, is_playing, clamped);
            state.persist_session();
            let _ = app_handle.emit("player:state", snap);
        }
        MediaControlEvent::SeekBy(dir, dur) => {
            let has_loaded_stream = !state.current_streams.lock().is_empty();
            let delta = match dir {
                SeekDirection::Forward => dur.as_secs_f64(),
                SeekDirection::Backward => -dur.as_secs_f64(),
            };
            let (clamped, is_playing, snap) = {
                let mut ps = state.player_state.lock();
                let secs = apply_smtc_seek_delta(&mut ps, delta);
                (secs, ps.is_playing, ps.clone())
            };
            if has_loaded_stream {
                state.audio.send(AudioCommand::Seek(clamped));
            }
            sync_smtc_and_discord(&state, is_playing, clamped);
            state.persist_session();
            let _ = app_handle.emit("player:state", snap);
        }
        _ => {}
    }) {
        tracing::warn!("Failed to attach Windows SMTC handler: {err}");
        return None;
    }

    tracing::info!("Windows SMTC media controls attached");
    Some(controls)
}

/// Build the Windows System Tray icon and context menu (Show/Hide, Play/Pause, Next, Previous, Quit).
pub fn init_system_tray(app: &AppHandle, state: SharedAppState) -> tauri::Result<()> {
    let show_item = MenuItem::with_id(app, "tray_show", "Show / Hide Bragi", true, None::<&str>)?;
    let sep1 = PredefinedMenuItem::separator(app)?;
    let play_item = MenuItem::with_id(app, "tray_play_pause", "Play / Pause", true, None::<&str>)?;
    let next_item = MenuItem::with_id(app, "tray_next", "Next Track", true, None::<&str>)?;
    let prev_item = MenuItem::with_id(app, "tray_prev", "Previous Track", true, None::<&str>)?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let quit_item = MenuItem::with_id(app, "tray_quit", "Quit Bragi", true, None::<&str>)?;

    let menu = Menu::with_items(
        app,
        &[
            &show_item, &sep1, &play_item, &next_item, &prev_item, &sep2, &quit_item,
        ],
    )?;

    let icon = tauri::image::Image::from_bytes(include_bytes!("../../icons/bragi-tray-32.png"))
        .ok()
        .or_else(|| app.default_window_icon().cloned());

    let mut builder = TrayIconBuilder::with_id("bragi-tray")
        .tooltip("Bragi")
        .menu(&menu)
        .show_menu_on_left_click(false);

    if let Some(ic) = icon {
        builder = builder.icon(ic);
    }

    let state_menu = state.clone();
    builder
        .on_menu_event(move |app, event| match event.id.as_ref() {
            "tray_show" => toggle_main_window(app),
            "tray_play_pause" => {
                let needs_cold_load = state_menu.current_streams.lock().is_empty();
                let (transition, snap) = {
                    let mut ps = state_menu.player_state.lock();
                    let Some(transition) =
                        crate::commands::apply_toggle_play_pause_state(&mut ps, needs_cold_load)
                    else {
                        return;
                    };
                    if !transition.next_playing && transition.cancelled_buffering {
                        let _ = state_menu.next_playback_generation();
                    }
                    (transition, ps.clone())
                };
                if transition.next_playing && needs_cold_load {
                    let app_h = app.clone();
                    let st = state_menu.clone();
                    tauri::async_runtime::spawn(async move {
                        crate::commands::resume_restored_track(app_h, st).await;
                    });
                } else {
                    state_menu.audio.send(if transition.next_playing {
                        AudioCommand::Play
                    } else {
                        AudioCommand::Pause
                    });
                    state_menu
                        .update_smtc_playback(transition.next_playing, transition.position_secs);
                    state_menu.discord.update_track(
                        transition.track,
                        transition.next_playing,
                        transition.position_secs,
                        transition.duration_secs,
                    );
                    if !transition.next_playing {
                        state_menu.persist_session();
                    }
                }
                let _ = app.emit("player:state", snap);
            }
            "tray_next" => {
                let _ = app.emit("player:media-key", "next");
            }
            "tray_prev" => {
                let _ = app.emit("player:media-key", "previous");
            }
            "tray_quit" => {
                state_menu.persist_config();
                state_menu.persist_session();
                state_menu.discord.clear();
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                toggle_main_window(tray.app_handle());
            }
        })
        .build(app)?;

    Ok(())
}

pub fn toggle_main_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let visible = win.is_visible().unwrap_or(true);
        if visible {
            let _ = win.hide();
            if let Some(st) = app.try_state::<SharedAppState>() {
                st.window_visible.store(false, Ordering::Relaxed);
            }
        } else {
            let _ = win.show();
            if let Some(st) = app.try_state::<SharedAppState>() {
                st.window_visible.store(true, Ordering::Relaxed);
            }
            let _ = win.unminimize();
            let _ = win.set_focus();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{apply_smtc_seek_delta, apply_smtc_set_position};
    use crate::commands::{apply_pause_state, apply_stop_state, apply_toggle_play_pause_state};
    use crate::models::{PlayerStateSnapshot, TrackItem};

    fn sample_track() -> TrackItem {
        TrackItem {
            video_id: "dQw4w9WgXcQ".into(),
            title: "Sample Track".into(),
            artist: "Sample Artist".into(),
            artist_id: None,
            album: None,
            album_id: None,
            duration_secs: 200,
            thumbnail_url: String::new(),
        }
    }

    #[test]
    fn smtc_seek_helpers_clamp_bounds_and_ignore_non_finite_values() {
        let mut ps = PlayerStateSnapshot {
            current_track: Some(sample_track()),
            is_playing: true,
            position_secs: 50.0,
            duration_secs: 200.0,
            ..Default::default()
        };

        assert_eq!(apply_smtc_set_position(&mut ps, -15.0), 0.0);
        assert_eq!(ps.position_secs, 0.0);

        assert_eq!(apply_smtc_set_position(&mut ps, 350.0), 200.0);
        assert_eq!(ps.position_secs, 200.0);

        assert_eq!(apply_smtc_set_position(&mut ps, 75.5), 75.5);
        assert_eq!(ps.position_secs, 75.5);

        assert_eq!(apply_smtc_set_position(&mut ps, f64::NAN), 0.0);
        assert_eq!(ps.position_secs, 0.0);

        assert_eq!(apply_smtc_set_position(&mut ps, f64::INFINITY), 0.0);
        assert_eq!(ps.position_secs, 0.0);

        // Delta seeking forwards, backwards, clamping to [0, duration], and preserving position on non-finite deltas.
        ps.position_secs = 195.0;
        assert_eq!(apply_smtc_seek_delta(&mut ps, 10.0), 200.0);
        assert_eq!(ps.position_secs, 200.0);

        assert_eq!(apply_smtc_seek_delta(&mut ps, -10.0), 190.0);
        assert_eq!(ps.position_secs, 190.0);

        assert_eq!(apply_smtc_seek_delta(&mut ps, -500.0), 0.0);
        assert_eq!(ps.position_secs, 0.0);

        ps.position_secs = 42.0;
        assert_eq!(apply_smtc_seek_delta(&mut ps, f64::NAN), 42.0);
        assert_eq!(ps.position_secs, 42.0);

        assert_eq!(apply_smtc_seek_delta(&mut ps, f64::INFINITY), 42.0);
        assert_eq!(ps.position_secs, 42.0);

        assert_eq!(apply_smtc_seek_delta(&mut ps, f64::NEG_INFINITY), 42.0);
        assert_eq!(ps.position_secs, 42.0);
    }

    #[test]
    fn smtc_stop_and_pause_transitions_reset_buffering_and_allow_clean_cold_reload() {
        let mut ps = PlayerStateSnapshot {
            current_track: Some(sample_track()),
            is_playing: true,
            is_buffering: true,
            position_secs: 64.5,
            duration_secs: 200.0,
            ..Default::default()
        };

        // Explicit Stop clears playing, buffering, and resets position to 0.0.
        apply_stop_state(&mut ps);
        assert!(!ps.is_playing);
        assert!(!ps.is_buffering);
        assert_eq!(ps.position_secs, 0.0);

        // Next Play after Stop (with cleared streams -> needs_cold_load = true) triggers cold reload.
        let resumed = apply_toggle_play_pause_state(&mut ps, true)
            .expect("cold reload after SMTC Stop should transition");
        assert!(resumed.next_playing);
        assert!(!resumed.cancelled_buffering);
        assert!(ps.is_playing);
        assert!(ps.is_buffering);
        assert_eq!(resumed.position_secs, 0.0);

        // Explicit SMTC Pause while still buffering cancels buffering and clears both flags.
        assert!(apply_pause_state(&mut ps));
        assert!(!ps.is_playing);
        assert!(!ps.is_buffering);

        // Pausing when not buffering returns false.
        ps.is_playing = true;
        assert!(!apply_pause_state(&mut ps));
        assert!(!ps.is_playing);
        assert!(!ps.is_buffering);
    }
}
