use crate::models::{AuthState, DeviceLoginPrompt};
use crate::state::SharedAppState;
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_opener::OpenerExt;

pub const YTM_LOGIN_WINDOW_LABEL: &str = "ytm-login";
const YTM_SIGNIN_URL: &str = "https://accounts.google.com/ServiceLogin?service=youtube&continue=https%3A%2F%2Fmusic.youtube.com%2F";

// --- YouTube Music Authentication (Ephemeral WebView2 Popup + Paste Cookie Fallback) ---

#[tauri::command]
pub async fn get_auth_state(state: State<'_, SharedAppState>) -> Result<AuthState, String> {
    Ok(state.auth.get_state().await)
}

/// Open an isolated, ephemeral Tauri WebView2 window directly to YouTube Music sign-in.
/// Zero IPC permissions are granted to this window; the instant `music.youtube.com` loads
/// with valid session cookies (`SAPISID`/`__Secure-3PAPISID`), cookies are persisted exclusively
/// in Windows Credential Manager and the popup window is destroyed immediately.
#[tauri::command]
pub async fn start_ytm_webview_login(
    app: AppHandle,
    state: State<'_, SharedAppState>,
) -> Result<(), String> {
    let generation = state.auth.next_login_generation();

    if let Some(existing) = app.get_webview_window(YTM_LOGIN_WINDOW_LABEL) {
        let _ = existing.destroy();
    }

    let login_url = tauri::Url::parse(YTM_SIGNIN_URL)
        .map_err(|e| format!("Invalid YouTube Music login URL: {e}"))?;
    let profile_dir = state.app_data_dir.join("ytm-auth-webview");

    WebviewWindowBuilder::new(
        &app,
        YTM_LOGIN_WINDOW_LABEL,
        WebviewUrl::External(login_url),
    )
    .title("Sign in to YouTube Music — Bragi")
    .inner_size(520.0, 700.0)
    .center()
    .data_directory(profile_dir)
    .incognito(true)
    .browser_extensions_enabled(false)
    .on_download(|_, _| {
        tracing::warn!("Blocked unexpected file download in ytm-login popup");
        false
    })
    .on_navigation(|url| {
        let allowed = crate::auth::is_allowed_login_navigation_url(url);
        if !allowed {
            tracing::warn!(
                "Blocked unexpected navigation in ytm-login popup: {}://{:?}",
                url.scheme(),
                url.host_str()
            );
        }
        allowed
    })
    .build()
    .map_err(|e| format!("Failed to open YouTube Music sign-in window: {e}"))?;

    let app_h = app.clone();
    let st = state.inner().clone();
    tauri::async_runtime::spawn(async move {
        let ytm_origin = match tauri::Url::parse("https://music.youtube.com/") {
            Ok(u) => u,
            Err(_) => return,
        };

        loop {
            tokio::time::sleep(std::time::Duration::from_millis(900)).await;
            if !st.auth.is_login_generation_current(generation) {
                return;
            }
            let Some(win) = app_h.get_webview_window(YTM_LOGIN_WINDOW_LABEL) else {
                let _ = app_h.emit("auth:webview-closed", ());
                st.auth.purge_webview_profile_dir(Some(generation)).await;
                return;
            };

            let on_ytm = win
                .url()
                .ok()
                .and_then(|u| {
                    u.host_str()
                        .map(|h| h.eq_ignore_ascii_case("music.youtube.com"))
                })
                .unwrap_or(false);
            if !on_ytm {
                continue;
            }

            let Ok(cookies) = win.cookies_for_url(ytm_origin.clone()) else {
                continue;
            };
            let has_sapisid = cookies.iter().any(|c| {
                matches!(c.name(), "SAPISID" | "__Secure-3PAPISID") && !c.value().is_empty()
            });
            let has_sid = cookies.iter().any(|c| {
                matches!(c.name(), "SID" | "__Secure-3PSID" | "__Secure-1PSID")
                    && !c.value().is_empty()
            });
            if !has_sapisid || !has_sid {
                continue;
            }

            let cookie_header = cookies
                .iter()
                .map(|c| format!("{}={}", c.name(), c.value()))
                .collect::<Vec<_>>()
                .join("; ");

            match st
                .auth
                .complete_cookie_login(&st.http, &st.rustypipe, &cookie_header, Some(generation))
                .await
            {
                Ok(auth_state) => {
                    st.fetch_cache.lock().invalidate_library();
                    st.next_prefetch.lock().clear();
                    let _ = win.destroy();
                    let _ = app_h.emit("auth:state-changed", auth_state);
                    st.auth.purge_webview_profile_dir(Some(generation)).await;
                    return;
                }
                Err(e) if e.starts_with("Failed to store session") => {
                    tracing::error!("YouTube Music popup sign-in storage failed: {e}");
                    let _ = win.destroy();
                    let _ = app_h.emit("auth:webview-error", e);
                    st.auth.purge_webview_profile_dir(Some(generation)).await;
                    return;
                }
                Err(e) => {
                    tracing::debug!("Waiting for full YouTube Music session cookies: {e}");
                }
            }
        }
    });

    Ok(())
}

#[tauri::command]
pub async fn cancel_ytm_login(
    app: AppHandle,
    state: State<'_, SharedAppState>,
) -> Result<(), String> {
    let generation = state.auth.cancel_pending_login().await;
    if let Some(win) = app.get_webview_window(YTM_LOGIN_WINDOW_LABEL) {
        let _ = win.destroy();
    }
    let st = state.inner().clone();
    tauri::async_runtime::spawn(async move {
        st.auth.purge_webview_profile_dir(Some(generation)).await;
    });
    Ok(())
}

#[tauri::command]
pub async fn login_with_cookie(
    app: AppHandle,
    state: State<'_, SharedAppState>,
    cookie_input: String,
) -> Result<AuthState, String> {
    if cookie_input.len() > crate::auth::MAX_COOKIE_INPUT_BYTES {
        return Err(
            "Cookie input is too large (max 512 KB). Export only music.youtube.com cookies and try again."
                .into(),
        );
    }
    let generation = state.auth.next_login_generation();
    if let Some(win) = app.get_webview_window(YTM_LOGIN_WINDOW_LABEL) {
        let _ = win.destroy();
        let st = state.inner().clone();
        tauri::async_runtime::spawn(async move {
            st.auth.purge_webview_profile_dir(Some(generation)).await;
        });
    }
    let auth_state = state
        .auth
        .complete_cookie_login(
            &state.http,
            &state.rustypipe,
            &cookie_input,
            Some(generation),
        )
        .await?;
    state.fetch_cache.lock().invalidate_library();
    state.next_prefetch.lock().clear();
    let _ = app.emit("auth:state-changed", auth_state.clone());
    Ok(auth_state)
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
    if !crate::auth::is_valid_device_verification_url(&prompt.verification_url) {
        return Err("Refusing to open unexpected verification URL".into());
    }
    let _ = app
        .opener()
        .open_url(&prompt.verification_url, None::<&str>);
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
        state.fetch_cache.lock().invalidate_library();
        state.next_prefetch.lock().clear();
        let _ = app.emit("auth:state-changed", auth_state.clone());
    }
    Ok(res)
}

#[tauri::command]
pub async fn cancel_browser_login(state: State<'_, SharedAppState>) -> Result<(), String> {
    let _ = state.auth.cancel_pending_login().await;
    Ok(())
}

#[tauri::command]
pub async fn logout(app: AppHandle, state: State<'_, SharedAppState>) -> Result<AuthState, String> {
    if let Some(win) = app.get_webview_window(YTM_LOGIN_WINDOW_LABEL) {
        let _ = win.destroy();
    }
    state.fetch_cache.lock().clear();
    state.next_prefetch.lock().clear();
    let cleared = state.auth.logout(&state.rustypipe).await;
    state.fetch_cache.lock().clear();
    state.next_prefetch.lock().clear();
    let _ = app.emit("auth:state-changed", cleared.clone());
    Ok(cleared)
}

#[cfg(test)]
mod tests {
    use super::YTM_LOGIN_WINDOW_LABEL;
    use serde_json::Value;

    #[test]
    fn ytm_login_window_label_is_isolated_from_main_capability() {
        let label = YTM_LOGIN_WINDOW_LABEL;
        assert_eq!(label, "ytm-login");
        assert_ne!(label, "main");

        let capability: Value =
            serde_json::from_str(include_str!("../../capabilities/default.json"))
                .expect("capabilities/default.json must be valid JSON");
        let windows = capability["windows"]
            .as_array()
            .expect("capabilities/default.json must define a windows array");

        assert!(
            !windows.iter().any(|w| {
                w.as_str()
                    .is_some_and(|w_label| w_label == label || w_label == "*")
            }),
            "ytm-login popup must never be granted default IPC capabilities"
        );
    }
}
