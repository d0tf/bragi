use crate::models::{AuthState, DeviceLoginPrompt};
use keyring::Entry;
use reqwest::Client;
use rustypipe::cache::CacheStorage;
use rustypipe::client::{OauthDeviceCode, RustyPipe};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tokio::sync::Mutex;

const KEYRING_SERVICE: &str = "bragi-desktop";
const KEYRING_CACHE_USER: &str = "rustypipe-oauth-cache";
const SENSITIVE_CACHE_KEYS: [&str; 2] = ["oauth_token", "auth_cookie"];

trait SecretStore: Send + Sync {
    fn get(&self) -> Option<String>;
    fn set(&self, value: &str) -> Result<(), String>;
    fn delete(&self);
}

struct OsKeyringStore;

impl SecretStore for OsKeyringStore {
    fn get(&self) -> Option<String> {
        Entry::new(KEYRING_SERVICE, KEYRING_CACHE_USER)
            .ok()
            .and_then(|entry| entry.get_password().ok())
            .filter(|secret| !secret.is_empty())
    }

    fn set(&self, value: &str) -> Result<(), String> {
        let entry =
            Entry::new(KEYRING_SERVICE, KEYRING_CACHE_USER).map_err(|e| e.to_string())?;
        entry.set_password(value).map_err(|e| e.to_string())
    }

    fn delete(&self) {
        if let Ok(entry) = Entry::new(KEYRING_SERVICE, KEYRING_CACHE_USER) {
            let _ = entry.delete_credential();
        }
    }
}

/// CacheStorage adapter storing sensitive RustyPipe OAuth credentials exclusively in
/// Windows Credential Manager and non-sensitive cache data in an app-data file.
pub struct SecureCacheStorage {
    fallback_file: PathBuf,
    secrets: Box<dyn SecretStore>,
}

impl SecureCacheStorage {
    pub fn new(fallback_file: PathBuf) -> Self {
        Self {
            fallback_file,
            secrets: Box::new(OsKeyringStore),
        }
    }

    #[cfg(test)]
    fn with_secret_store(fallback_file: PathBuf, secrets: Box<dyn SecretStore>) -> Self {
        Self {
            fallback_file,
            secrets,
        }
    }

    fn write_sanitized_file(&self, obj: &serde_json::Map<String, Value>) {
        match serde_json::to_string(&Value::Object(obj.clone())) {
            Ok(serialized) => {
                if let Some(parent) = self.fallback_file.parent() {
                    if let Err(e) = std::fs::create_dir_all(parent) {
                        tracing::warn!("Failed to create RustyPipe cache directory: {e}");
                        return;
                    }
                }
                if let Err(e) = std::fs::write(&self.fallback_file, serialized) {
                    tracing::warn!("Failed to write sanitized RustyPipe cache file: {e}");
                }
            }
            Err(e) => {
                tracing::warn!("Failed to serialize sanitized RustyPipe cache: {e}");
            }
        }
    }
}

impl CacheStorage for SecureCacheStorage {
    fn write(&self, data: &str) {
        let Ok(Value::Object(mut obj)) = serde_json::from_str::<Value>(data) else {
            tracing::warn!("Unexpected non-object RustyPipe cache payload; skipping persistence");
            return;
        };

        let mut secret_map = serde_json::Map::new();
        for key in SENSITIVE_CACHE_KEYS {
            if let Some(val) = obj.remove(key) {
                if !val.is_null() {
                    secret_map.insert(key.to_string(), val);
                }
            }
        }

        if secret_map.is_empty() {
            self.secrets.delete();
        } else {
            match serde_json::to_string(&Value::Object(secret_map)) {
                Ok(secret_json) => {
                    if let Err(e) = self.secrets.set(&secret_json) {
                        tracing::warn!("Failed to persist OAuth credentials to OS keyring: {e}");
                    }
                }
                Err(e) => {
                    tracing::warn!("Failed to serialize OAuth credentials for OS keyring: {e}");
                }
            }
        }

        self.write_sanitized_file(&obj);
    }

    fn read(&self) -> Option<String> {
        let mut base_map = std::fs::read_to_string(&self.fallback_file)
            .ok()
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            .and_then(|val| match val {
                Value::Object(map) => Some(map),
                _ => None,
            })
            .unwrap_or_default();

        let mut disk_had_sensitive = false;
        let mut legacy_disk_secrets = serde_json::Map::new();
        for key in SENSITIVE_CACHE_KEYS {
            if let Some(val) = base_map.remove(key) {
                disk_had_sensitive = true;
                if !val.is_null() {
                    legacy_disk_secrets.insert(key.to_string(), val);
                }
            }
        }

        let secret_obj = self
            .secrets
            .get()
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            .and_then(|val| match val {
                Value::Object(map) => Some(map),
                _ => None,
            });

        let mut merged_secrets = serde_json::Map::new();
        if let Some(secret_map) = secret_obj {
            let has_non_secret_keys = secret_map
                .keys()
                .any(|k| !SENSITIVE_CACHE_KEYS.contains(&k.as_str()));
            if base_map.is_empty() && has_non_secret_keys {
                for (k, v) in &secret_map {
                    if !SENSITIVE_CACHE_KEYS.contains(&k.as_str()) {
                        base_map.insert(k.clone(), v.clone());
                    }
                }
            }

            for key in SENSITIVE_CACHE_KEYS {
                if let Some(val) = secret_map.get(key) {
                    if !val.is_null() {
                        merged_secrets.insert(key.to_string(), val.clone());
                    }
                }
            }
        }

        if disk_had_sensitive {
            let mut needs_secret_migration = false;
            for (k, v) in legacy_disk_secrets {
                if !merged_secrets.contains_key(&k) {
                    merged_secrets.insert(k, v);
                    needs_secret_migration = true;
                }
            }

            if needs_secret_migration {
                match serde_json::to_string(&Value::Object(merged_secrets.clone())) {
                    Ok(secret_json) => {
                        if let Err(e) = self.secrets.set(&secret_json) {
                            tracing::warn!(
                                "Failed to migrate legacy OAuth credentials to OS keyring: {e}"
                            );
                        }
                    }
                    Err(e) => {
                        tracing::warn!(
                            "Failed to serialize migrated OAuth credentials for OS keyring: {e}"
                        );
                    }
                }
            }

            self.write_sanitized_file(&base_map);
        }

        for (k, v) in merged_secrets {
            base_map.insert(k, v);
        }

        if base_map.is_empty() {
            None
        } else {
            serde_json::to_string(&Value::Object(base_map)).ok()
        }
    }
}

pub struct AuthManager {
    pending_code: Arc<Mutex<Option<OauthDeviceCode>>>,
    state: Arc<Mutex<AuthState>>,
    fallback_file: PathBuf,
    login_generation: Arc<AtomicU64>,
}

impl AuthManager {
    pub fn new(fallback_file: PathBuf) -> Self {
        Self {
            pending_code: Arc::new(Mutex::new(None)),
            state: Arc::new(Mutex::new(AuthState::default())),
            fallback_file,
            login_generation: Arc::new(AtomicU64::new(0)),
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
        let generation = self.login_generation.fetch_add(1, Ordering::SeqCst) + 1;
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

        let mut pending = self.pending_code.lock().await;
        if self.login_generation.load(Ordering::SeqCst) != generation {
            return Err("Browser login was cancelled".into());
        }
        *pending = Some(code);
        Ok(prompt)
    }

    /// Step 2: Poll once to check if the user finished clicking Allow in their default browser.
    pub async fn poll_login_once(
        &self,
        http: &Client,
        rp: &RustyPipe,
    ) -> Result<Option<AuthState>, String> {
        let generation = self.login_generation.load(Ordering::SeqCst);
        let code_opt = self.pending_code.lock().await.take();
        let Some(code) = code_opt else {
            return Ok(None);
        };

        match rp.user_auth_login(&code).await {
            Ok(true) => {
                if self.login_generation.load(Ordering::SeqCst) != generation {
                    let _ = rp.user_auth_logout().await;
                    return Ok(None);
                }
                let state = build_authenticated_state(http, rp).await;
                if self.login_generation.load(Ordering::SeqCst) != generation {
                    let _ = rp.user_auth_logout().await;
                    return Ok(None);
                }
                *self.state.lock().await = state.clone();
                Ok(Some(state))
            }
            Ok(false) => {
                let mut pending = self.pending_code.lock().await;
                if self.login_generation.load(Ordering::SeqCst) == generation {
                    *pending = Some(code);
                }
                Ok(None)
            }
            Err(e) => {
                if self.login_generation.load(Ordering::SeqCst) != generation {
                    return Ok(None);
                }
                Err(format!("Browser login failed or expired: {e}"))
            }
        }
    }

    pub async fn cancel_pending_login(&self) {
        let mut pending = self.pending_code.lock().await;
        self.login_generation.fetch_add(1, Ordering::SeqCst);
        *pending = None;
    }

    pub async fn logout(&self, rp: &RustyPipe) -> AuthState {
        {
            let mut pending = self.pending_code.lock().await;
            self.login_generation.fetch_add(1, Ordering::SeqCst);
            *pending = None;
        }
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

    struct MockSecretStore {
        slot: Arc<std::sync::Mutex<Option<String>>>,
    }

    impl MockSecretStore {
        fn new() -> (Self, Arc<std::sync::Mutex<Option<String>>>) {
            let slot = Arc::new(std::sync::Mutex::new(None));
            (Self { slot: slot.clone() }, slot)
        }
    }

    impl SecretStore for MockSecretStore {
        fn get(&self) -> Option<String> {
            self.slot.lock().unwrap().clone()
        }

        fn set(&self, value: &str) -> Result<(), String> {
            *self.slot.lock().unwrap() = Some(value.to_string());
            Ok(())
        }

        fn delete(&self) {
            *self.slot.lock().unwrap() = None;
        }
    }

    struct TempCacheFile(PathBuf);

    impl TempCacheFile {
        fn unique(label: &str) -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let id = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "bragi-test-{label}-{}-{id}.json",
                std::process::id()
            ));
            let _ = std::fs::remove_file(&path);
            Self(path)
        }

        fn path(&self) -> PathBuf {
            self.0.clone()
        }
    }

    impl Drop for TempCacheFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    #[test]
    fn cache_storage_keeps_oauth_token_out_of_disk_file() {
        let temp = TempCacheFile::unique("isolate");
        let (store, slot) = MockSecretStore::new();
        let storage = SecureCacheStorage::with_secret_store(temp.path(), Box::new(store));

        let payload = json!({
            "oauth_token": {
                "token": "ya29.super-secret-access-token",
                "refresh_token": "1//super-secret-refresh-token"
            },
            "auth_cookie": "SAPISID=secret-cookie-value",
            "client_version": "2.20250401.01.00"
        });
        storage.write(&payload.to_string());

        let disk_contents =
            std::fs::read_to_string(temp.path()).expect("sanitized cache file should exist");
        assert!(!disk_contents.contains("oauth_token"));
        assert!(!disk_contents.contains("auth_cookie"));
        assert!(!disk_contents.contains("ya29.super-secret-access-token"));
        assert!(!disk_contents.contains("1//super-secret-refresh-token"));
        assert!(!disk_contents.contains("SAPISID=secret-cookie-value"));
        assert!(disk_contents.contains("2.20250401.01.00"));

        let stored_secret = slot
            .lock()
            .unwrap()
            .clone()
            .expect("secret should be persisted in mock store");
        assert!(stored_secret.contains("ya29.super-secret-access-token"));
        assert!(stored_secret.contains("SAPISID=secret-cookie-value"));

        let merged_raw = storage.read().expect("merged cache should be readable");
        let merged: Value = serde_json::from_str(&merged_raw).expect("valid merged JSON");
        assert_eq!(
            merged.pointer("/oauth_token/token").and_then(Value::as_str),
            Some("ya29.super-secret-access-token")
        );
        assert_eq!(
            merged.get("auth_cookie").and_then(Value::as_str),
            Some("SAPISID=secret-cookie-value")
        );
        assert_eq!(
            merged.get("client_version").and_then(Value::as_str),
            Some("2.20250401.01.00")
        );
    }

    #[test]
    fn cache_storage_handles_payload_over_2kb_without_stale_token() {
        let temp = TempCacheFile::unique("over2kb");
        let (store, _slot) = MockSecretStore::new();
        let storage = SecureCacheStorage::with_secret_store(temp.path(), Box::new(store));

        let initial = json!({
            "oauth_token": { "token": "tok_v1" },
            "client_version": "1.0"
        });
        storage.write(&initial.to_string());

        let large_js = "function decipher(a){return a.split('').reverse().join('');}//".repeat(80);
        assert!(large_js.len() > 4096);
        let refreshed = json!({
            "oauth_token": { "token": "tok_v2" },
            "client_version": "2.0",
            "deobfuscator": large_js
        });
        let refreshed_str = refreshed.to_string();
        assert!(refreshed_str.len() > 4096);
        storage.write(&refreshed_str);

        let disk_contents =
            std::fs::read_to_string(temp.path()).expect("sanitized cache file should exist");
        assert!(!disk_contents.contains("tok_v1"));
        assert!(!disk_contents.contains("tok_v2"));
        assert!(!disk_contents.contains("oauth_token"));

        let merged_raw = storage.read().expect("merged cache should be readable");
        let merged: Value = serde_json::from_str(&merged_raw).expect("valid merged JSON");
        assert_eq!(
            merged.pointer("/oauth_token/token").and_then(Value::as_str),
            Some("tok_v2")
        );
        assert_eq!(
            merged.get("deobfuscator").and_then(Value::as_str),
            Some(large_js.as_str())
        );
    }

    #[test]
    fn cache_storage_deletes_secret_when_oauth_token_cleared() {
        let temp = TempCacheFile::unique("clear");
        let (store, slot) = MockSecretStore::new();
        let storage = SecureCacheStorage::with_secret_store(temp.path(), Box::new(store));

        let with_token = json!({
            "oauth_token": { "token": "tok_active" },
            "client_version": "1.0"
        });
        storage.write(&with_token.to_string());
        assert!(slot.lock().unwrap().is_some());

        let cleared = json!({
            "oauth_token": null,
            "client_version": "1.0"
        });
        storage.write(&cleared.to_string());

        assert!(slot.lock().unwrap().is_none());

        let read_raw = storage.read().expect("non-secret cache should still exist");
        let read_val: Value = serde_json::from_str(&read_raw).expect("valid JSON");
        assert!(read_val.get("oauth_token").is_none());
        assert_eq!(
            read_val.get("client_version").and_then(Value::as_str),
            Some("1.0")
        );
    }

    #[test]
    fn cache_storage_migrates_legacy_plaintext_disk_file() {
        let temp = TempCacheFile::unique("legacy");
        let (store, slot) = MockSecretStore::new();
        let storage = SecureCacheStorage::with_secret_store(temp.path(), Box::new(store));

        let legacy_disk = json!({
            "oauth_token": { "token": "legacy_plaintext_tok" },
            "client_version": "legacy_1.0"
        });
        std::fs::write(temp.path(), legacy_disk.to_string()).expect("seed legacy disk file");

        let read_raw = storage.read().expect("legacy cache should be readable");
        let read_val: Value = serde_json::from_str(&read_raw).expect("valid JSON");
        assert_eq!(
            read_val
                .pointer("/oauth_token/token")
                .and_then(Value::as_str),
            Some("legacy_plaintext_tok")
        );
        assert_eq!(
            read_val.get("client_version").and_then(Value::as_str),
            Some("legacy_1.0")
        );

        let migrated_secret = slot
            .lock()
            .unwrap()
            .clone()
            .expect("legacy token should be migrated into mock keyring");
        assert!(migrated_secret.contains("legacy_plaintext_tok"));

        let rewritten_disk =
            std::fs::read_to_string(temp.path()).expect("sanitized disk file should remain");
        assert!(!rewritten_disk.contains("oauth_token"));
        assert!(!rewritten_disk.contains("legacy_plaintext_tok"));
        assert!(rewritten_disk.contains("legacy_1.0"));
    }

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

    #[tokio::test]
    async fn cancel_pending_login_advances_generation_and_clears_code() {
        let temp = TempCacheFile::unique("cancel-gen");
        let (store, _slot) = MockSecretStore::new();
        let mgr = AuthManager::new(temp.path());

        let initial_generation = mgr.login_generation.load(Ordering::SeqCst);
        mgr.cancel_pending_login().await;
        let next_generation = mgr.login_generation.load(Ordering::SeqCst);

        assert_eq!(next_generation, initial_generation + 1);
        assert!(mgr.pending_code.lock().await.is_none());

        let http = Client::new();
        let rp = RustyPipe::builder()
            .storage(Box::new(SecureCacheStorage::with_secret_store(
                temp.path(),
                Box::new(store),
            )))
            .build()
            .expect("failed to construct test RustyPipe client");

        let poll_res = mgr
            .poll_login_once(&http, &rp)
            .await
            .expect("poll_login_once without pending code should not error");
        assert!(poll_res.is_none());
    }
}
