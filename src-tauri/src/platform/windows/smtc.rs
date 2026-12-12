use crate::state::SharedAppState;
use souvlaki::{MediaControlEvent, MediaControls, PlatformConfig, SeekDirection};
use tauri::{AppHandle, Manager};

#[cfg(target_os = "windows")]
static SMTC_PARKING_HWND: std::sync::OnceLock<Option<usize>> = std::sync::OnceLock::new();

#[cfg(target_os = "windows")]
fn create_smtc_parking_hwnd() -> Option<*mut std::ffi::c_void> {
    use windows::Win32::Foundation::HINSTANCE;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, WINDOW_EX_STYLE, WS_POPUP};
    use windows::core::{PCWSTR, w};

    let hmodule = unsafe { GetModuleHandleW(PCWSTR::null()) }.ok()?;
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            w!("BragiSMTC"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(HINSTANCE(hmodule.0)),
            None,
        )
    }
    .ok()?;
    Some(hwnd.0)
}

pub(super) fn parking_smtc_hwnd() -> Option<*mut std::ffi::c_void> {
    #[cfg(target_os = "windows")]
    {
        (*SMTC_PARKING_HWND.get_or_init(|| create_smtc_parking_hwnd().map(|ptr| ptr as usize)))
            .map(|addr| addr as *mut std::ffi::c_void)
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

/// Attach Windows System Media Transport Controls (SMTC) so hardware media keys
/// and the Windows 10/11 volume flyout display track art and control Bragi.
pub fn init_windows_smtc(app: &AppHandle, state: SharedAppState) -> Option<MediaControls> {
    #[cfg(target_os = "windows")]
    let hwnd = parking_smtc_hwnd().or_else(|| {
        app.get_webview_window("main")
            .and_then(|w| w.hwnd().ok().map(|h| h.0))
    });
    #[cfg(target_os = "windows")]
    hwnd?;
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
        MediaControlEvent::Play => crate::commands::play_internal(&app_handle, &state),
        MediaControlEvent::Pause => crate::commands::pause_internal(&app_handle, &state),
        MediaControlEvent::Toggle => {
            let _ = crate::commands::toggle_play_pause_internal(&app_handle, &state);
        }
        MediaControlEvent::Next => {
            let app_h = app_handle.clone();
            let st = state.clone();
            tauri::async_runtime::spawn(async move {
                let _ = crate::commands::advance_playback_next(app_h, st, false, None).await;
            });
        }
        MediaControlEvent::Previous => {
            let app_h = app_handle.clone();
            let st = state.clone();
            tauri::async_runtime::spawn(async move {
                let _ = crate::commands::advance_playback_previous(app_h, st).await;
            });
        }
        MediaControlEvent::Stop => crate::commands::stop_internal(&app_handle, &state),
        MediaControlEvent::SetPosition(pos) => {
            let _ =
                crate::commands::seek_to_clamped_internal(&app_handle, &state, pos.0.as_secs_f64());
        }
        MediaControlEvent::Seek(dir) => {
            let delta = match dir {
                SeekDirection::Forward => 10.0,
                SeekDirection::Backward => -10.0,
            };
            let _ = crate::commands::seek_delta_internal(&app_handle, &state, delta);
        }
        MediaControlEvent::SeekBy(dir, dur) => {
            let delta = match dir {
                SeekDirection::Forward => dur.as_secs_f64(),
                SeekDirection::Backward => -dur.as_secs_f64(),
            };
            let _ = crate::commands::seek_delta_internal(&app_handle, &state, delta);
        }
        _ => {}
    }) {
        tracing::warn!("Failed to attach Windows SMTC handler: {err}");
        return None;
    }

    tracing::info!("Windows SMTC media controls attached");
    Some(controls)
}

pub(super) fn rebind_windows_smtc(app: &AppHandle, state: &SharedAppState) {
    *state.smtc.lock() = None;
    let new_controls = init_windows_smtc(app, state.clone());
    *state.smtc.lock() = new_controls;
    let (track_opt, is_playing, pos) = {
        let ps = state.player_state.lock();
        (ps.current_track.clone(), ps.is_playing, ps.position_secs)
    };
    if let Some(track) = track_opt {
        state.update_smtc_metadata(&track);
        state.update_smtc_playback(is_playing, pos);
    }
}

#[cfg(test)]
mod tests {
    use crate::commands::{
        apply_pause_state, apply_smtc_seek_delta, apply_smtc_set_position, apply_stop_state,
        apply_toggle_play_pause_state,
    };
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
