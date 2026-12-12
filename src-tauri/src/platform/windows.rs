use crate::audio::engine::AudioCommand;
use crate::state::{SavedWindowGeometry, SharedAppState};
use parking_lot::Mutex;
use souvlaki::{MediaControlEvent, MediaControls, PlatformConfig, SeekDirection};
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, WindowEvent};

const MAX_WEBVIEW_RECOVERIES: usize = 3;
const WEBVIEW_RECOVERY_WINDOW: Duration = Duration::from_secs(15);

const RECOVERY_IDLE: u8 = 0;
const RECOVERY_ACTIVE: u8 = 1;
const RECOVERY_PENDING_SHOW: u8 = 2;

static MAIN_WINDOW_RECOVERY_STATE: AtomicU8 = AtomicU8::new(RECOVERY_IDLE);

fn is_recovering_in(state: &AtomicU8) -> bool {
    state.load(Ordering::Acquire) != RECOVERY_IDLE
}

pub(crate) fn is_recovering_main_window() -> bool {
    is_recovering_in(&MAIN_WINDOW_RECOVERY_STATE)
}

fn queue_show_if_recovering_in(state: &AtomicU8) -> bool {
    let mut cur = state.load(Ordering::Acquire);
    loop {
        match cur {
            RECOVERY_IDLE => return false,
            RECOVERY_PENDING_SHOW => return true,
            RECOVERY_ACTIVE => {
                match state.compare_exchange_weak(
                    RECOVERY_ACTIVE,
                    RECOVERY_PENDING_SHOW,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                ) {
                    Ok(_) => return true,
                    Err(next) => cur = next,
                }
            }
            _ => return false,
        }
    }
}

fn queue_show_if_recovering() -> bool {
    queue_show_if_recovering_in(&MAIN_WINDOW_RECOVERY_STATE)
}

struct MainWindowRecoveryGuard<'a> {
    state: &'a AtomicU8,
}

impl<'a> MainWindowRecoveryGuard<'a> {
    fn try_acquire_in(state: &'a AtomicU8) -> Option<Self> {
        state
            .compare_exchange(
                RECOVERY_IDLE,
                RECOVERY_ACTIVE,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .ok()
            .map(|_| Self { state })
    }

    fn release_and_take_pending(self) -> bool {
        let prev = self.state.swap(RECOVERY_IDLE, Ordering::AcqRel);
        std::mem::forget(self);
        prev == RECOVERY_PENDING_SHOW
    }

    fn clear_pending_show(&self) {
        let _ = self.state.compare_exchange(
            RECOVERY_PENDING_SHOW,
            RECOVERY_ACTIVE,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
    }
}

impl MainWindowRecoveryGuard<'static> {
    fn try_acquire() -> Option<Self> {
        Self::try_acquire_in(&MAIN_WINDOW_RECOVERY_STATE)
    }
}

impl Drop for MainWindowRecoveryGuard<'_> {
    fn drop(&mut self) {
        self.state.store(RECOVERY_IDLE, Ordering::Release);
    }
}

fn should_recreate_window_on_tray_click(has_main_window: bool, is_recovering: bool) -> bool {
    !has_main_window && !is_recovering
}

fn should_attach_lifecycle_on_startup(
    started_minimized: bool,
    unload_webview_in_tray: bool,
) -> bool {
    !(started_minimized && unload_webview_in_tray)
}

pub fn should_attach_main_lifecycle_on_startup(
    started_minimized: bool,
    unload_webview_in_tray: bool,
) -> bool {
    should_attach_lifecycle_on_startup(started_minimized, unload_webview_in_tray)
}

struct WebViewRecoveryTracker {
    attempts: VecDeque<Instant>,
}

impl WebViewRecoveryTracker {
    fn new() -> Self {
        Self {
            attempts: VecDeque::with_capacity(MAX_WEBVIEW_RECOVERIES),
        }
    }

    fn record_and_allow(&mut self, now: Instant) -> bool {
        while let Some(&oldest) = self.attempts.front() {
            if now.saturating_duration_since(oldest) >= WEBVIEW_RECOVERY_WINDOW {
                self.attempts.pop_front();
            } else {
                break;
            }
        }
        if self.attempts.len() >= MAX_WEBVIEW_RECOVERIES {
            return false;
        }
        self.attempts.push_back(now);
        true
    }
}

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

fn parking_smtc_hwnd() -> Option<*mut std::ffi::c_void> {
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
        MediaControlEvent::Play => {
            let needs_cold_load = state.current_streams.lock().is_empty();
            let (cold_load, patch, pos) = {
                let mut ps = state.player_state.lock();
                if ps.current_track.is_none() || (ps.is_playing && ps.is_buffering) {
                    return;
                }
                ps.is_playing = true;
                let cold_load = if needs_cold_load {
                    ps.is_buffering = true;
                    ps.error_message = None;
                    let generation = state.next_playback_generation();
                    ps.current_track
                        .clone()
                        .map(|track| (track, ps.position_secs.max(0.0), generation))
                } else {
                    None
                };
                (cold_load, ps.controls_patch(), ps.position_secs)
            };
            if let Some((track, start_secs, generation)) = cold_load {
                let app_h = app_handle.clone();
                let st = state.clone();
                tauri::async_runtime::spawn(async move {
                    crate::commands::resume_restored_track(
                        app_h, st, track, start_secs, generation,
                    )
                    .await;
                });
            } else {
                state.audio.send(AudioCommand::Play);
                sync_smtc_and_discord(&state, true, pos);
            }
            let _ = app_handle.emit("player:controls", patch);
        }
        MediaControlEvent::Pause => {
            let (patch, pos) = {
                let mut ps = state.player_state.lock();
                if crate::commands::apply_pause_state(&mut ps) {
                    let _ = state.next_playback_generation();
                }
                (ps.controls_patch(), ps.position_secs)
            };
            state.audio.send(AudioCommand::Pause);
            sync_smtc_and_discord(&state, false, pos);
            state.persist_session_async();
            let _ = app_handle.emit("player:controls", patch);
        }
        MediaControlEvent::Toggle => {
            let needs_cold_load = state.current_streams.lock().is_empty();
            let (transition, cold_load_generation, patch) = {
                let mut ps = state.player_state.lock();
                let Some(transition) =
                    crate::commands::apply_toggle_play_pause_state(&mut ps, needs_cold_load)
                else {
                    return;
                };
                let cold_gen = if transition.next_playing && needs_cold_load {
                    Some(state.next_playback_generation())
                } else {
                    if !transition.next_playing && transition.cancelled_buffering {
                        let _ = state.next_playback_generation();
                    }
                    None
                };
                (transition, cold_gen, ps.controls_patch())
            };
            if let Some(generation) = cold_load_generation {
                let app_h = app_handle.clone();
                let st = state.clone();
                let track = transition.track;
                let start_secs = transition.position_secs.max(0.0);
                tauri::async_runtime::spawn(async move {
                    crate::commands::resume_restored_track(
                        app_h, st, track, start_secs, generation,
                    )
                    .await;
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
                    state.persist_session_async();
                }
            }
            let _ = app_handle.emit("player:controls", patch);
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
        MediaControlEvent::Stop => {
            let _ = state.next_playback_generation();
            state.current_streams.lock().clear();
            let patch = {
                let mut ps = state.player_state.lock();
                crate::commands::apply_stop_state(&mut ps);
                ps.controls_patch()
            };
            state.audio.send(AudioCommand::Stop);
            state.update_smtc_stopped();
            state.discord.clear();
            state.persist_session_async();
            let _ = app_handle.emit("player:controls", patch);
        }
        MediaControlEvent::SetPosition(pos) => {
            let has_loaded_stream = !state.current_streams.lock().is_empty();
            let (clamped, is_playing, patch) = {
                let mut ps = state.player_state.lock();
                let secs = apply_smtc_set_position(&mut ps, pos.0.as_secs_f64());
                (secs, ps.is_playing, ps.controls_patch())
            };
            if has_loaded_stream {
                state.audio.send(AudioCommand::Seek(clamped));
            }
            sync_smtc_and_discord(&state, is_playing, clamped);
            state.persist_session_async();
            let _ = app_handle.emit("player:controls", patch);
        }
        MediaControlEvent::Seek(dir) => {
            let has_loaded_stream = !state.current_streams.lock().is_empty();
            let delta = match dir {
                SeekDirection::Forward => 10.0,
                SeekDirection::Backward => -10.0,
            };
            let (clamped, is_playing, patch) = {
                let mut ps = state.player_state.lock();
                let secs = apply_smtc_seek_delta(&mut ps, delta);
                (secs, ps.is_playing, ps.controls_patch())
            };
            if has_loaded_stream {
                state.audio.send(AudioCommand::Seek(clamped));
            }
            sync_smtc_and_discord(&state, is_playing, clamped);
            state.persist_session_async();
            let _ = app_handle.emit("player:controls", patch);
        }
        MediaControlEvent::SeekBy(dir, dur) => {
            let has_loaded_stream = !state.current_streams.lock().is_empty();
            let delta = match dir {
                SeekDirection::Forward => dur.as_secs_f64(),
                SeekDirection::Backward => -dur.as_secs_f64(),
            };
            let (clamped, is_playing, patch) = {
                let mut ps = state.player_state.lock();
                let secs = apply_smtc_seek_delta(&mut ps, delta);
                (secs, ps.is_playing, ps.controls_patch())
            };
            if has_loaded_stream {
                state.audio.send(AudioCommand::Seek(clamped));
            }
            sync_smtc_and_discord(&state, is_playing, clamped);
            state.persist_session_async();
            let _ = app_handle.emit("player:controls", patch);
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
                let (transition, cold_load_generation, patch) = {
                    let mut ps = state_menu.player_state.lock();
                    let Some(transition) =
                        crate::commands::apply_toggle_play_pause_state(&mut ps, needs_cold_load)
                    else {
                        return;
                    };
                    let cold_gen = if transition.next_playing && needs_cold_load {
                        Some(state_menu.next_playback_generation())
                    } else {
                        if !transition.next_playing && transition.cancelled_buffering {
                            let _ = state_menu.next_playback_generation();
                        }
                        None
                    };
                    (transition, cold_gen, ps.controls_patch())
                };
                if let Some(generation) = cold_load_generation {
                    let app_h = app.clone();
                    let st = state_menu.clone();
                    let track = transition.track;
                    let start_secs = transition.position_secs.max(0.0);
                    tauri::async_runtime::spawn(async move {
                        crate::commands::resume_restored_track(
                            app_h, st, track, start_secs, generation,
                        )
                        .await;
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
                        state_menu.persist_session_async();
                    }
                }
                let _ = app.emit("player:controls", patch);
            }
            "tray_next" => {
                let app_h = app.clone();
                let st = state_menu.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = crate::commands::advance_playback_next(app_h, st, false, None).await;
                });
            }
            "tray_prev" => {
                let app_h = app.clone();
                let st = state_menu.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = crate::commands::advance_playback_previous(app_h, st).await;
                });
            }
            "tray_quit" => {
                state_menu.quitting.store(true, Ordering::Release);
                state_menu.persist_config();
                state_menu.persist_session();
                state_menu.discord.clear();
                cleanup_ephemeral_login_on_quit(app, &state_menu);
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

fn rebind_windows_smtc(app: &AppHandle, state: &SharedAppState) {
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

fn capture_window_geometry(win: &tauri::WebviewWindow, state: &SharedAppState) {
    if win.is_minimized().unwrap_or(false) {
        return;
    }

    let maximized = win.is_maximized().unwrap_or(false);
    if maximized {
        let mut geom = state.saved_window_geometry.lock();
        if let Some(existing) = geom.as_mut() {
            existing.maximized = true;
        } else if let (Ok(pos), Ok(size)) = (win.outer_position(), win.inner_size()) {
            if size.width > 0 && size.height > 0 && pos.x > -16000 && pos.y > -16000 {
                *geom = Some(SavedWindowGeometry {
                    x: pos.x,
                    y: pos.y,
                    width: size.width,
                    height: size.height,
                    maximized: true,
                });
            }
        }
        return;
    }

    if let (Ok(pos), Ok(size)) = (win.outer_position(), win.inner_size()) {
        if size.width > 0 && size.height > 0 && pos.x > -16000 && pos.y > -16000 {
            *state.saved_window_geometry.lock() = Some(SavedWindowGeometry {
                x: pos.x,
                y: pos.y,
                width: size.width,
                height: size.height,
                maximized: false,
            });
        }
    }
}

async fn unload_main_window_to_tray(
    app: AppHandle,
    state: SharedAppState,
    guard: MainWindowRecoveryGuard<'static>,
) {
    if let Some(win) = app.get_webview_window("main") {
        state.window_parked_in_tray.store(true, Ordering::Release);
        if let Err(err) = win.destroy() {
            tracing::warn!("Failed to destroy main window on tray unload: {err}");
            state.window_parked_in_tray.store(false, Ordering::Release);
            let _ = win.hide();
        } else {
            tokio::time::sleep(Duration::from_millis(180)).await;
        }
    }
    let should_reopen = guard.release_and_take_pending();

    if should_reopen && !state.quitting.load(Ordering::Acquire) {
        recreate_main_window(app, state).await;
    }
}

pub(crate) fn cleanup_ephemeral_login_on_quit(app: &AppHandle, state: &SharedAppState) {
    if let Some(login_win) = app.get_webview_window(crate::commands::YTM_LOGIN_WINDOW_LABEL) {
        let _ = login_win.destroy();
    }
    state.auth.purge_webview_profile_dir_sync();
}

fn send_main_window_to_tray_inner(app: &AppHandle, state: &SharedAppState, capture_geometry: bool) {
    state.window_visible.store(false, Ordering::Relaxed);
    if let Some(win) = app.get_webview_window("main") {
        if capture_geometry {
            capture_window_geometry(&win, state);
        }
        let _ = win.hide();
        let should_unload = state.config.lock().general.unload_webview_in_tray
            && app
                .get_webview_window(crate::commands::YTM_LOGIN_WINDOW_LABEL)
                .is_none();
        if should_unload && let Some(guard) = MainWindowRecoveryGuard::try_acquire() {
            state.window_parked_in_tray.store(true, Ordering::Release);
            tauri::async_runtime::spawn(unload_main_window_to_tray(
                app.clone(),
                state.clone(),
                guard,
            ));
        }
    }
}

pub fn send_main_window_to_tray(app: &AppHandle, state: &SharedAppState) {
    send_main_window_to_tray_inner(app, state, true);
}

pub fn send_startup_window_to_tray(app: &AppHandle, state: &SharedAppState) {
    send_main_window_to_tray_inner(app, state, false);
}

const MIN_MONITOR_INTERSECTION_PX: i64 = 48;

fn is_valid_restore_geometry(geom: &SavedWindowGeometry) -> bool {
    geom.width > 0 && geom.height > 0 && geom.x > -16000 && geom.y > -16000
}

fn resolve_window_geometry_for_monitors(
    geom: &SavedWindowGeometry,
    monitors: &[(i32, i32, u32, u32)],
) -> Option<(i32, i32, u32, u32)> {
    if !is_valid_restore_geometry(geom) {
        return None;
    }

    let gx1 = geom.x as i64;
    let gy1 = geom.y as i64;
    let gx2 = gx1 + geom.width as i64;
    let gy2 = gy1 + geom.height as i64;

    let best_monitor = monitors
        .iter()
        .filter_map(|&(mx, my, mw, mh)| {
            if mw == 0 || mh == 0 {
                return None;
            }
            let mx1 = mx as i64;
            let my1 = my as i64;
            let mx2 = mx1 + mw as i64;
            let my2 = my1 + mh as i64;

            let inter_w = (gx2.min(mx2) - gx1.max(mx1)).max(0);
            let inter_h = (gy2.min(my2) - gy1.max(my1)).max(0);

            let min_w = (geom.width as i64)
                .min(mw as i64)
                .min(MIN_MONITOR_INTERSECTION_PX);
            let min_h = (geom.height as i64)
                .min(mh as i64)
                .min(MIN_MONITOR_INTERSECTION_PX);

            if inter_w >= min_w && inter_h >= min_h {
                Some(((inter_w as u64) * (inter_h as u64), mw, mh))
            } else {
                None
            }
        })
        .max_by_key(|&(area, _, _)| area);

    best_monitor.map(|(_, mw, mh)| (geom.x, geom.y, geom.width.min(mw), geom.height.min(mh)))
}

#[cfg(test)]
fn geometry_intersects_any_monitor(
    geom: &SavedWindowGeometry,
    monitors: &[(i32, i32, u32, u32)],
) -> bool {
    resolve_window_geometry_for_monitors(geom, monitors).is_some()
}

async fn recreate_main_window(app: AppHandle, state: SharedAppState) {
    let Some(guard) = MainWindowRecoveryGuard::try_acquire() else {
        return;
    };

    let using_parking_hwnd = parking_smtc_hwnd().is_some();
    if !using_parking_hwnd {
        // Unhook old SMTC controls before destroying the fallback main HWND.
        *state.smtc.lock() = None;
    }
    if let Some(old_win) = app.get_webview_window("main") {
        state.window_parked_in_tray.store(true, Ordering::Release);
        let _ = old_win.destroy();
        tokio::time::sleep(Duration::from_millis(180)).await;
    }

    let Some(win_cfg) = app.config().app.windows.first().cloned() else {
        tracing::error!("No main window config found; staying in Tray");
        state.window_parked_in_tray.store(true, Ordering::Release);
        state.window_visible.store(false, Ordering::Relaxed);
        return;
    };

    match tauri::WebviewWindowBuilder::from_config(&app, &win_cfg)
        .and_then(|b| b.visible(false).build())
    {
        Ok(new_win) => {
            if let Some(geom) = *state.saved_window_geometry.lock() {
                let monitors: Vec<(i32, i32, u32, u32)> = new_win
                    .available_monitors()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|m| {
                        let wa = m.work_area();
                        if wa.size.width > 0 && wa.size.height > 0 {
                            (wa.position.x, wa.position.y, wa.size.width, wa.size.height)
                        } else {
                            let pos = m.position();
                            let size = m.size();
                            (pos.x, pos.y, size.width, size.height)
                        }
                    })
                    .collect();

                if let Some((x, y, width, height)) =
                    resolve_window_geometry_for_monitors(&geom, &monitors)
                {
                    // Position on the target monitor first so tao handles any WM_DPICHANGED
                    // before physical dimensions are applied while still hidden.
                    let _ = new_win.set_position(tauri::PhysicalPosition::new(x, y));
                    // Flush the event-loop position message so WM_DPICHANGED finishes before set_size.
                    let _ = new_win.outer_position();
                    let _ = new_win.set_size(tauri::PhysicalSize::new(width, height));
                }

                if geom.maximized {
                    let _ = new_win.maximize();
                }
            }
            attach_main_window_lifecycle(app.clone(), new_win.clone(), state.clone());
            if !using_parking_hwnd {
                rebind_windows_smtc(&app, &state);
            }
            guard.clear_pending_show();
            state.window_parked_in_tray.store(false, Ordering::Release);
            state.window_visible.store(true, Ordering::Relaxed);
            let _ = new_win.show();
            let _ = new_win.set_focus();
        }
        Err(err) => {
            tracing::error!("Failed to recreate Bragi main window: {err}");
            state.window_parked_in_tray.store(true, Ordering::Release);
            state.window_visible.store(false, Ordering::Relaxed);
        }
    }
}

async fn park_dead_main_window_in_tray(app: AppHandle, state: SharedAppState) {
    let Some(_guard) = MainWindowRecoveryGuard::try_acquire() else {
        return;
    };
    state.window_parked_in_tray.store(true, Ordering::Release);
    state.window_visible.store(false, Ordering::Relaxed);
    if parking_smtc_hwnd().is_none() {
        *state.smtc.lock() = None;
    }
    if let Some(dead_win) = app.get_webview_window("main") {
        let _ = dead_win.destroy();
        tokio::time::sleep(Duration::from_millis(180)).await;
    }
}

/// Hint WebView2 to run with its low-memory target level (`ICoreWebView2_19`).
pub fn apply_low_memory_webview_settings(win: &tauri::WebviewWindow) {
    #[cfg(target_os = "windows")]
    {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, ICoreWebView2_19,
        };
        use windows::core::Interface;

        let res = win.with_webview(|wv| unsafe {
            let Ok(core) = wv.controller().CoreWebView2() else {
                return;
            };
            match core.cast::<ICoreWebView2_19>() {
                Ok(wv19) => {
                    if let Err(err) =
                        wv19.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW)
                    {
                        tracing::warn!("SetMemoryUsageTargetLevel(LOW) failed: {err}");
                    } else {
                        tracing::info!("Applied WebView2 MemoryUsageTargetLevel::Low");
                    }
                }
                Err(err) => {
                    tracing::warn!(
                        "WebView2 runtime lacks ICoreWebView2_19 low-memory API ({err}); continuing normally"
                    );
                }
            }
        });
        if let Err(err) = res {
            tracing::warn!("Failed to schedule WebView2 low-memory configuration: {err}");
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = win;
}

pub fn attach_main_window_lifecycle(
    app: AppHandle,
    win: tauri::WebviewWindow,
    state: SharedAppState,
) {
    apply_low_memory_webview_settings(&win);
    attach_webview_process_failed_recovery(app.clone(), &win, state.clone());
    let win_clone = win.clone();
    win.on_window_event(move |event| match event {
        WindowEvent::CloseRequested { api, .. } => {
            state.persist_config();
            state.persist_session();
            let close_to_tray = state.config.lock().general.close_to_tray;
            if close_to_tray {
                api.prevent_close();
                send_main_window_to_tray(&app, &state);
            } else {
                state.quitting.store(true, Ordering::Release);
                state.discord.clear();
                cleanup_ephemeral_login_on_quit(&app, &state);
            }
        }
        WindowEvent::Resized(_) => {
            let min_to_tray = state.config.lock().general.minimize_to_tray;
            if min_to_tray && win_clone.is_minimized().unwrap_or(false) {
                send_main_window_to_tray(&app, &state);
            } else {
                capture_window_geometry(&win_clone, &state);
            }
        }
        WindowEvent::Moved(_) => {
            capture_window_geometry(&win_clone, &state);
        }
        WindowEvent::Focused(true) => {
            state.window_visible.store(true, Ordering::Relaxed);
        }
        _ => {}
    });
}

/// Attach a native WebView2 `ProcessFailed` handler so if the renderer or browser process
/// crashes or is killed in Task Manager (`RESULT_CODE_KILLED`), Bragi automatically heals
/// its frameless UI without leaving a stuck Edge error page or interrupting audio playback.
pub fn attach_webview_process_failed_recovery(
    app: AppHandle,
    win: &tauri::WebviewWindow,
    state: SharedAppState,
) {
    #[cfg(target_os = "windows")]
    {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            COREWEBVIEW2_PROCESS_FAILED_KIND,
            COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
            COREWEBVIEW2_PROCESS_FAILED_KIND_FRAME_RENDER_PROCESS_EXITED,
            COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED,
        };
        use webview2_com::ProcessFailedEventHandler;

        static RECOVERY_TRACKER: std::sync::OnceLock<Arc<Mutex<WebViewRecoveryTracker>>> =
            std::sync::OnceLock::new();
        let tracker = Arc::clone(
            RECOVERY_TRACKER.get_or_init(|| Arc::new(Mutex::new(WebViewRecoveryTracker::new()))),
        );

        let _ = win.with_webview(move |wv| unsafe {
            let Ok(core_wv) = wv.controller().CoreWebView2() else {
                return;
            };
            let app_cb = app.clone();
            let state_cb = state.clone();
            let tracker_cb = Arc::clone(&tracker);
            let handler = ProcessFailedEventHandler::create(Box::new(move |sender, args| {
                let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                if let Some(args) = args {
                    let _ = args.ProcessFailedKind(&mut kind);
                }
                if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED
                    || kind == COREWEBVIEW2_PROCESS_FAILED_KIND_FRAME_RENDER_PROCESS_EXITED
                {
                    if tracker_cb.lock().record_and_allow(Instant::now()) {
                        tracing::warn!(
                            "WebView2 renderer exited (kind={}); auto-reloading Bragi UI",
                            kind.0
                        );
                        if let Some(wv_sender) = sender {
                            let _ = wv_sender.Reload();
                        }
                    } else {
                        tracing::error!(
                            "WebView2 renderer crash-loop threshold exceeded; hiding window to Tray"
                        );
                        if let Some(main_win) = app_cb.get_webview_window("main") {
                            let _ = main_win.hide();
                        }
                        state_cb.window_visible.store(false, Ordering::Relaxed);
                    }
                } else if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED {
                    if tracker_cb.lock().record_and_allow(Instant::now()) {
                        tracing::warn!(
                            "WebView2 browser process exited; recreating Bragi window cleanly"
                        );
                        tauri::async_runtime::spawn(recreate_main_window(
                            app_cb.clone(),
                            state_cb.clone(),
                        ));
                    } else {
                        tracing::error!(
                            "WebView2 browser process crash-loop threshold exceeded; staying in Tray"
                        );
                        tauri::async_runtime::spawn(park_dead_main_window_in_tray(
                            app_cb.clone(),
                            state_cb.clone(),
                        ));
                    }
                } else {
                    tracing::warn!("WebView2 auxiliary process exited (kind={})", kind.0);
                }
                Ok(())
            }));
            let mut token = 0i64;
            if let Err(err) = core_wv.add_ProcessFailed(&handler, &mut token) {
                tracing::warn!("Failed to register WebView2 ProcessFailed handler: {err}");
            }
        });
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (app, win, state);
    }
}

pub fn show_or_recreate_main_window(app: &AppHandle) {
    if queue_show_if_recovering() {
        return;
    }
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.show();
        if let Some(st) = app.try_state::<SharedAppState>() {
            st.window_parked_in_tray.store(false, Ordering::Release);
            st.window_visible.store(true, Ordering::Relaxed);
        }
        let _ = win.unminimize();
        let _ = win.set_focus();
    } else if should_recreate_window_on_tray_click(false, is_recovering_main_window()) {
        if let Some(st) = app.try_state::<SharedAppState>() {
            tauri::async_runtime::spawn(recreate_main_window(app.clone(), st.inner().clone()));
        }
    }
}

pub fn toggle_main_window(app: &AppHandle) {
    if queue_show_if_recovering() {
        return;
    }
    if let Some(win) = app.get_webview_window("main") {
        let visible = win.is_visible().unwrap_or(false) && !win.is_minimized().unwrap_or(false);
        if visible {
            if let Some(st) = app.try_state::<SharedAppState>() {
                send_main_window_to_tray(app, st.inner());
            } else {
                let _ = win.hide();
            }
        } else {
            show_or_recreate_main_window(app);
        }
    } else if should_recreate_window_on_tray_click(false, is_recovering_main_window()) {
        if let Some(st) = app.try_state::<SharedAppState>() {
            tauri::async_runtime::spawn(recreate_main_window(app.clone(), st.inner().clone()));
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

    #[test]
    fn webview_recovery_tracker_caps_attempts_within_window_and_recovers_after_cooldown() {
        let mut tracker = super::WebViewRecoveryTracker::new();
        let t0 = std::time::Instant::now();

        assert!(tracker.record_and_allow(t0));
        assert!(tracker.record_and_allow(t0 + std::time::Duration::from_secs(2)));
        assert!(tracker.record_and_allow(t0 + std::time::Duration::from_secs(4)));
        // 4th failure within 15s window is rejected to prevent infinite crash loops
        assert!(!tracker.record_and_allow(t0 + std::time::Duration::from_secs(6)));

        // Once the oldest attempt expires past 15s, recovery is permitted again
        assert!(tracker.record_and_allow(t0 + std::time::Duration::from_secs(16)));
    }

    #[test]
    fn recovery_guard_prevents_concurrent_recreation_and_tray_recreate_predicate_gates_cleanly() {
        assert!(!super::should_recreate_window_on_tray_click(true, false));
        assert!(!super::should_recreate_window_on_tray_click(true, true));
        assert!(!super::should_recreate_window_on_tray_click(false, true));
        assert!(super::should_recreate_window_on_tray_click(false, false));

        let recovery = super::AtomicU8::new(super::RECOVERY_IDLE);
        {
            let guard = super::MainWindowRecoveryGuard::try_acquire_in(&recovery)
                .expect("first recovery guard acquisition should succeed");
            assert!(super::is_recovering_in(&recovery));
            assert!(
                super::MainWindowRecoveryGuard::try_acquire_in(&recovery).is_none(),
                "concurrent recovery acquisition must be rejected"
            );
            drop(guard);
        }
        assert!(!super::is_recovering_in(&recovery));
    }

    #[test]
    fn startup_lifecycle_predicate_and_pending_show_handoff_flag_behave_cleanly() {
        assert!(super::should_attach_lifecycle_on_startup(false, false));
        assert!(super::should_attach_lifecycle_on_startup(false, true));
        assert!(super::should_attach_lifecycle_on_startup(true, false));
        assert!(!super::should_attach_lifecycle_on_startup(true, true));

        let recovery = super::AtomicU8::new(super::RECOVERY_IDLE);
        assert!(!super::is_recovering_in(&recovery));
        assert!(!super::queue_show_if_recovering_in(&recovery));
        assert_eq!(
            recovery.load(super::Ordering::Acquire),
            super::RECOVERY_IDLE
        );

        // Acquiring transitions IDLE -> ACTIVE; releasing without queued show returns false.
        let guard = super::MainWindowRecoveryGuard::try_acquire_in(&recovery)
            .expect("acquire from IDLE should succeed");
        assert!(super::is_recovering_in(&recovery));
        assert!(super::MainWindowRecoveryGuard::try_acquire_in(&recovery).is_none());
        assert!(!guard.release_and_take_pending());
        assert!(!super::is_recovering_in(&recovery));

        // Queuing show during recovery transitions ACTIVE -> PENDING_SHOW, cannot be clobbered
        // by a rejected try_acquire_in, and is atomically consumed on release_and_take_pending.
        let guard = super::MainWindowRecoveryGuard::try_acquire_in(&recovery)
            .expect("re-acquire after release should succeed");
        assert!(super::queue_show_if_recovering_in(&recovery));
        assert!(super::queue_show_if_recovering_in(&recovery));
        assert_eq!(
            recovery.load(super::Ordering::Acquire),
            super::RECOVERY_PENDING_SHOW
        );
        assert!(super::MainWindowRecoveryGuard::try_acquire_in(&recovery).is_none());
        assert_eq!(
            recovery.load(super::Ordering::Acquire),
            super::RECOVERY_PENDING_SHOW
        );
        assert!(guard.release_and_take_pending());
        assert!(!super::is_recovering_in(&recovery));
        assert!(!super::queue_show_if_recovering_in(&recovery));

        // clear_pending_show resets PENDING_SHOW -> ACTIVE without releasing the guard.
        let guard = super::MainWindowRecoveryGuard::try_acquire_in(&recovery)
            .expect("acquire for clear_pending_show test should succeed");
        assert!(super::queue_show_if_recovering_in(&recovery));
        guard.clear_pending_show();
        assert!(super::is_recovering_in(&recovery));
        assert_eq!(
            recovery.load(super::Ordering::Acquire),
            super::RECOVERY_ACTIVE
        );
        assert!(!guard.release_and_take_pending());
        assert!(!super::is_recovering_in(&recovery));

        // Dropping guard from PENDING_SHOW still resets state back to IDLE.
        let guard = super::MainWindowRecoveryGuard::try_acquire_in(&recovery)
            .expect("acquire for drop test should succeed");
        assert!(super::queue_show_if_recovering_in(&recovery));
        drop(guard);
        assert!(!super::is_recovering_in(&recovery));
    }

    #[test]
    fn saved_geometry_monitor_intersection_validates_and_clamps_correctly() {
        let monitors = [(0, 0, 1920, 1040), (-1920, 0, 1920, 1040)];
        let geom = |x, y, width, height| super::SavedWindowGeometry {
            x,
            y,
            width,
            height,
            maximized: false,
        };

        // 1. Rect on primary monitor is accepted unchanged.
        let on_primary = geom(120, 80, 1280, 820);
        assert!(super::geometry_intersects_any_monitor(
            &on_primary,
            &monitors
        ));
        assert_eq!(
            super::resolve_window_geometry_for_monitors(&on_primary, &monitors),
            Some((120, 80, 1280, 820))
        );

        // 2. Rect on negative-coordinate secondary monitor (-1920) is accepted.
        let on_secondary = geom(-1920, 100, 1280, 820);
        assert!(super::geometry_intersects_any_monitor(
            &on_secondary,
            &monitors
        ));
        assert_eq!(
            super::resolve_window_geometry_for_monitors(&on_secondary, &monitors),
            Some((-1920, 100, 1280, 820))
        );

        // 3. Rect stranded on disconnected monitor (-3840) is rejected.
        let disconnected = geom(-3840, 100, 1280, 820);
        assert!(!super::geometry_intersects_any_monitor(
            &disconnected,
            &monitors
        ));
        assert_eq!(
            super::resolve_window_geometry_for_monitors(&disconnected, &monitors),
            None
        );

        // 4. Minimized sentinel (-32000, -32000) is rejected even against broad monitors.
        let minimized = geom(-32000, -32000, 1280, 820);
        assert!(!super::geometry_intersects_any_monitor(
            &minimized,
            &[(-40000, -40000, 80000, 80000)]
        ));
        assert_eq!(
            super::resolve_window_geometry_for_monitors(&minimized, &monitors),
            None
        );

        // 5. Zero-size rects are rejected.
        assert!(!super::geometry_intersects_any_monitor(
            &geom(100, 100, 0, 820),
            &monitors
        ));
        assert!(!super::geometry_intersects_any_monitor(
            &geom(100, 100, 1280, 0),
            &monitors
        ));
        assert!(!super::geometry_intersects_any_monitor(
            &geom(100, 100, 0, 0),
            &monitors
        ));

        // 6. Oversized rect is clamped to the intersecting monitor's bounds.
        let oversized = geom(0, 0, 3840, 2160);
        assert!(super::geometry_intersects_any_monitor(
            &oversized, &monitors
        ));
        assert_eq!(
            super::resolve_window_geometry_for_monitors(&oversized, &monitors),
            Some((0, 0, 1920, 1040))
        );

        // Spanning rect picks the monitor with the largest intersection area and clamps to it.
        let multi_monitors = [(0, 0, 1920, 1040), (1920, 0, 1280, 720)];
        let spanning = geom(1850, 0, 1400, 900);
        assert_eq!(
            super::resolve_window_geometry_for_monitors(&spanning, &multi_monitors),
            Some((1850, 0, 1280, 720))
        );

        // Barely touching edge (< 48px intersection) is rejected so window re-centers cleanly.
        let sliver = geom(1905, 100, 1280, 820);
        assert!(!super::geometry_intersects_any_monitor(&sliver, &monitors));
    }
}
