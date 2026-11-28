use crate::audio::engine::AudioCommand;
use crate::state::SharedAppState;
use souvlaki::{MediaControlEvent, MediaControls, PlatformConfig};
use std::ffi::c_void;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager};

/// Attach Windows System Media Transport Controls (SMTC) so hardware media keys
/// and the Windows 10/11 volume flyout display track art and control Bragi.
pub fn init_windows_smtc(app: &AppHandle, state: SharedAppState) -> Option<MediaControls> {
    let main_win = app.get_webview_window("main")?;
    #[cfg(target_os = "windows")]
    let hwnd = main_win
        .hwnd()
        .ok()
        .map(|h| h.0 as *mut c_void);
    #[cfg(not(target_os = "windows"))]
    let hwnd: Option<*mut c_void> = None;

    let config = PlatformConfig {
        display_name: "Bragi",
        dbus_name: "com.bragi.desktop",
        hwnd,
    };

    let mut controls = MediaControls::new(config).ok()?;
    let app_handle = app.clone();

    let _ = controls.attach(move |event: MediaControlEvent| match event {
        MediaControlEvent::Play => {
            state.audio.send(AudioCommand::Play);
            state.player_state.lock().is_playing = true;
            let _ = app_handle.emit("player:state", state.player_state.lock().clone());
        }
        MediaControlEvent::Pause => {
            state.audio.send(AudioCommand::Pause);
            state.player_state.lock().is_playing = false;
            let _ = app_handle.emit("player:state", state.player_state.lock().clone());
        }
        MediaControlEvent::Toggle => {
            let next_playing = {
                let mut ps = state.player_state.lock();
                ps.is_playing = !ps.is_playing;
                ps.is_playing
            };
            state.audio.send(if next_playing {
                AudioCommand::Play
            } else {
                AudioCommand::Pause
            });
            let _ = app_handle.emit("player:state", state.player_state.lock().clone());
        }
        MediaControlEvent::Next => {
            let _ = app_handle.emit("player:media-key", "next");
        }
        MediaControlEvent::Previous => {
            let _ = app_handle.emit("player:media-key", "previous");
        }
        MediaControlEvent::Stop => {
            state.audio.send(AudioCommand::Stop);
            state.player_state.lock().is_playing = false;
            let _ = app_handle.emit("player:state", state.player_state.lock().clone());
        }
        MediaControlEvent::SetPosition(pos) => {
            let secs = pos.0.as_secs_f64();
            state.audio.send(AudioCommand::Seek(secs));
        }
        _ => {}
    });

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
        &[&show_item, &sep1, &play_item, &next_item, &prev_item, &sep2, &quit_item],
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
                let next_playing = {
                    let mut ps = state_menu.player_state.lock();
                    ps.is_playing = !ps.is_playing;
                    ps.is_playing
                };
                state_menu.audio.send(if next_playing {
                    AudioCommand::Play
                } else {
                    AudioCommand::Pause
                });
                let _ = app.emit("player:state", state_menu.player_state.lock().clone());
            }
            "tray_next" => {
                let _ = app.emit("player:media-key", "next");
            }
            "tray_prev" => {
                let _ = app.emit("player:media-key", "previous");
            }
            "tray_quit" => {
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
        } else {
            let _ = win.show();
            let _ = win.unminimize();
            let _ = win.set_focus();
        }
    }
}
