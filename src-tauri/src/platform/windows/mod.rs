mod smtc;
mod tray;
mod window_lifecycle;

pub use smtc::init_windows_smtc;
pub(crate) use tray::cleanup_ephemeral_login_on_quit;
pub use tray::init_system_tray;
pub(crate) use window_lifecycle::is_recovering_main_window;
pub use window_lifecycle::{
    apply_low_memory_webview_settings, attach_main_window_lifecycle,
    attach_webview_process_failed_recovery, send_main_window_to_tray, send_startup_window_to_tray,
    should_attach_main_lifecycle_on_startup, show_or_recreate_main_window, toggle_main_window,
};
