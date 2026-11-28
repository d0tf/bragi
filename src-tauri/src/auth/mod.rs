use crate::models::{AuthState, DeviceLoginPrompt};
use keyring::Entry;
use reqwest::Client;
use rustypipe::cache::CacheStorage;
use rustypipe::client::{OauthDeviceCode, RustyPipe};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::Mutex;

const KEYRING_SERVICE: &str = "bragi-desktop";
const KEYRING_CACHE_USER: &str = "rustypipe-oauth-cache";

/// CacheStorage adapter storing RustyPipe OAuth credentials in Windows Credential Manager
/// with app-data fallback when JS decipher cache grows past Windows Credential Manager's 2.5KB limit.
pub struct SecureCacheStorage {
    fallback_file: PathBuf,
}

impl SecureCacheStorage {
    pub fn new(fallback_file: PathBuf) -> Self {
        Self { fallback_file }
    }
}

impl CacheStorage for SecureCacheStorage {
    fn write(&self, data: &str) {
        if data.len() < 2000 {
            if let Ok(entry) = Entry::new(KEYRING_SERVICE, KEYRING_CACHE_USER) {
                let _ = entry.set_password(data);
            }
        }
        if let Some(parent) = self.fallback_file.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&self.fallback_file, data);
    }

    fn read(&self) -> Option<String> {
        if let Ok(entry) = Entry::new(KEYRING_SERVICE, KEYRING_CACHE_USER) {
            if let Ok(secret) = entry.get_password() {
                if !secret.is_empty() {
                    return Some(secret);
                }
            }
        }
        std::fs::read_to_string(&self.fallback_file).ok()
    }
}

pub struct AuthManager {
    pending_code: Arc<Mutex<Option<OauthDeviceCode>>>,
    state: Arc<Mutex<AuthState>>,
    fallback_file: PathBuf,
}

impl AuthManager {
    pub fn new(fallback_file: PathBuf) -> Self {
        Self {
            pending_code: Arc::new(Mutex::new(None)),
            state: Arc::new(Mutex::new(AuthState::default())),
            fallback_file,
        }
    }

    pub async fn get_state(&self) -> AuthState {
        self.state.lock().await.clone()
    }

    /// Check if an existing Google OAuth session is valid on startup and resolve real profile metadata.
    pub async fn check_existing_session(&self, http: &Client, rp: &RustyPipe) -> AuthState {
        let logged_in = rp.user_auth_check_login().await.is_ok();
        let next = if logged_in {
            build_authenticated_state(http, rp).await
        } else {
            AuthState::default()
        };
        *self.state.lock().await = next.clone();
        next
    }

    /// Step 1: Request a Google OAuth Device Code and return the pre-filled URL
    /// (`https://www.google.com/device?user_code=...`) to open in the user's default browser.
    pub async fn begin_default_browser_login(
        &self,
        rp: &RustyPipe,
    ) -> Result<DeviceLoginPrompt, String> {
        let code = rp
            .user_auth_get_code()
            .await
            .map_err(|e| format!("Failed to initiate Google browser login: {e}"))?;

        let prefilled_url = if code.verification_url.contains('?') {
            format!("{}&user_code={}", code.verification_url, code.user_code)
        } else {
            format!("{}?user_code={}", code.verification_url, code.user_code)
        };

        let prompt = DeviceLoginPrompt {
            user_code: code.user_code.clone(),
            verification_url: prefilled_url,
            expires_in_secs: code.expires_in,
        };

        *self.pending_code.lock().await = Some(code);
        Ok(prompt)
    }

    /// Step 2: Poll once to check if the user finished clicking Allow in their default browser.
    pub async fn poll_login_once(
        &self,
        http: &Client,
        rp: &RustyPipe,
    ) -> Result<Option<AuthState>, String> {
        let code_opt = self.pending_code.lock().await.take();
        let Some(code) = code_opt else {
            return Ok(None);
        };

        match rp.user_auth_login(&code).await {
            Ok(true) => {
                let state = build_authenticated_state(http, rp).await;
                *self.state.lock().await = state.clone();
                Ok(Some(state))
            }
            Ok(false) => {
                *self.pending_code.lock().await = Some(code);
                Ok(None)
            }
            Err(e) => Err(format!("Browser login failed or expired: {e}")),
        }
    }

    pub async fn cancel_pending_login(&self) {
        *self.pending_code.lock().await = None;
    }

    pub async fn logout(&self, rp: &RustyPipe) -> AuthState {
        let _ = rp.user_auth_logout().await;
        if let Ok(entry) = Entry::new(KEYRING_SERVICE, KEYRING_CACHE_USER) {
            let _ = entry.delete_credential();
        }
        let _ = std::fs::remove_file(&self.fallback_file);
        let cleared = AuthState::default();
        *self.state.lock().await = cleared.clone();
        cleared
    }
}

async fn build_authenticated_state(http: &Client, rp: &RustyPipe) -> AuthState {
    if let Ok(token) = rp.user_auth_access_token().await {
        if let Some(profile) = fetch_google_profile(http, &token).await {
            return profile;
        }
    }
    AuthState {
        is_logged_in: true,
        account_name: Some("Google Account".into()),
        account_handle: Some("Signed in via Default Browser".into()),
        avatar_url: None,
    }
}

/// Resolve the user's real Google / YouTube display name, @handle, and avatar URL
/// using TVHTML5 InnerTube `account_menu` with YouTube Data API v3 fallback.
async fn fetch_google_profile(http: &Client, access_token: &str) -> Option<AuthState> {
    // 1. Primary: TVHTML5 InnerTube account_menu (accepts TV OAuth Bearer natively)
    let tv_body = json!({
        "context": {
            "client": {
                "clientName": "TVHTML5",
                "clientVersion": "7.20250401.16.00",
                "hl": "en",
                "gl": "US"
            }
        }
    });

    if let Ok(resp) = http
        .post("https://www.youtube.com/youtubei/v1/account/account_menu?prettyPrint=false")
        .header("Authorization", format!("Bearer {access_token}"))
        .header("Origin", "https://www.youtube.com")
        .header("Referer", "https://www.youtube.com/tv")
        .header("X-YouTube-Client-Name", "7")
        .header("X-YouTube-Client-Version", "7.20250401.16.00")
        .json(&tv_body)
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(val) = resp.json::<Value>().await {
                if let Some(parsed) = parse_account_menu_profile(&val) {
                    return Some(parsed);
                }
            }
        }
    }

    // 2. Fallback: Official YouTube Data API v3 channels?part=snippet&mine=true
    if let Ok(resp) = http
        .get("https://www.googleapis.com/youtube/v3/channels?part=snippet&mine=true")
        .header("Authorization", format!("Bearer {access_token}"))
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(val) = resp.json::<Value>().await {
                if let Some(parsed) = parse_data_api_channel_profile(&val) {
                    return Some(parsed);
                }
            }
        }
    }

    None
}

pub fn parse_account_menu_profile(val: &Value) -> Option<AuthState> {
    let header = val
        .pointer("/actions/0/openPopupAction/popup/multiPageMenuRenderer/header/activeAccountHeaderRenderer")?;
    let name = header
        .pointer("/accountName/simpleText")
        .or_else(|| header.pointer("/accountName/runs/0/text"))
        .and_then(|v| v.as_str())?
        .trim()
        .to_string();
    if name.is_empty() {
        return None;
    }
    let handle = header
        .pointer("/channelHandle/simpleText")
        .or_else(|| header.pointer("/email/simpleText"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let avatar = header
        .pointer("/accountPhoto/thumbnails")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.last())
        .and_then(|t| t.get("url"))
        .and_then(|u| u.as_str())
        .map(|s| s.to_string());

    Some(AuthState {
        is_logged_in: true,
        account_name: Some(name),
        account_handle: handle,
        avatar_url: avatar,
    })
}

pub fn parse_data_api_channel_profile(val: &Value) -> Option<AuthState> {
    let snippet = val.pointer("/items/0/snippet")?;
    let name = snippet.get("title")?.as_str()?.trim().to_string();
    if name.is_empty() {
        return None;
    }
    let handle = snippet
        .get("customUrl")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let avatar = snippet
        .pointer("/thumbnails/high/url")
        .or_else(|| snippet.pointer("/thumbnails/default/url"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    Some(AuthState {
        is_logged_in: true,
        account_name: Some(name),
        account_handle: handle,
        avatar_url: avatar,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tvhtml5_account_menu_profile() {
        let sample = json!({
            "actions": [{
                "openPopupAction": {
                    "popup": {
                        "multiPageMenuRenderer": {
                            "header": {
                                "activeAccountHeaderRenderer": {
                                    "accountName": { "simpleText": "Naufal" },
                                    "channelHandle": { "simpleText": "@naufal" },
                                    "accountPhoto": {
                                        "thumbnails": [{ "url": "https://yt3.ggpht.com/avatar.jpg" }]
                                    }
                                }
                            }
                        }
                    }
                }
            }]
        });
        let prof = parse_account_menu_profile(&sample).expect("profile");
        assert_eq!(prof.account_name.as_deref(), Some("Naufal"));
        assert_eq!(prof.account_handle.as_deref(), Some("@naufal"));
        assert_eq!(prof.avatar_url.as_deref(), Some("https://yt3.ggpht.com/avatar.jpg"));
    }

    #[test]
    fn parses_data_api_channel_profile() {
        let sample = json!({
            "items": [{
                "snippet": {
                    "title": "Naufal Music",
                    "customUrl": "@naufalmusic",
                    "thumbnails": { "default": { "url": "https://example.com/a.jpg" } }
                }
            }]
        });
        let prof = parse_data_api_channel_profile(&sample).expect("profile");
        assert_eq!(prof.account_name.as_deref(), Some("Naufal Music"));
        assert_eq!(prof.account_handle.as_deref(), Some("@naufalmusic"));
    }
}
