use super::window_lifecycle::toggle_main_window;
use crate::state::SharedAppState;
use std::sync::atomic::Ordering;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

pub(crate) fn cleanup_ephemeral_login_on_quit(app: &AppHandle, state: &SharedAppState) {
    if let Some(login_win) = app.get_webview_window(crate::commands::YTM_LOGIN_WINDOW_LABEL) {
        let _ = login_win.destroy();
    }
    state.auth.purge_webview_profile_dir_sync();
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

    let icon = tauri::image::Image::from_bytes(include_bytes!("../../../icons/bragi-tray-32.png"))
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
                let _ = crate::commands::toggle_play_pause_internal(app, &state_menu);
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
